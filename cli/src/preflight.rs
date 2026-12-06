//! `coor preflight` (NeoTech/agent-swarm#265, #286): built-in host checks, the usage of the AI tool and the broker status; result format in docs/protocol.md, section 25.

use std::path::Path;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::preflight_checks::{builtin_checks, Check};
use crate::preflight_tool::{Tool, UsageTable};
use crate::preflight_usage::tool_usage_note;
use crate::{credentials, http, message, settings};

/// Exit code of `READY full`.
pub const EXIT_READY_FULL: u8 = 0;
/// Exit code of `READY review-only`.
pub const EXIT_READY_REVIEW: u8 = 10;
/// Exit code of `WAIT`.
pub const EXIT_WAIT: u8 = 20;
/// The longest reason that the broker stores.
pub const MAX_REASON: usize = 200;
/// The longest retry time that the broker stores: one day.
pub const MAX_RETRY: u64 = 86_400;

const USAGE: &str = "\
Usage: coor preflight [--tool claude|agy|codex|grok] [--model <name>] [--no-report] [settings]

Check this host before an agent starts a model session. Print one line:
  READY full | READY review-only | WAIT <reason> [retry=<seconds>]
Exit codes: 0 READY full, 10 READY review-only, 20 WAIT, other = preflight
error (treat it as WAIT).

The built-in checks: free disk space, 1-minute load, free memory, swap use,
the configured binaries, the gh login (optional), the usage of the AI tool,
the coor token, and an operator pause or a merge hold on the broker.
The result goes to the broker as the agent status (no channel message).
  --tool <program>  the CLI program of the agent, not the model (default
                    claude; markers such as CLAUDECODE win; a contradicting
                    --tool is a WAIT). claude, agy: 85% used = review-only,
                    95% or a failed usage command = WAIT. codex, grok: not
                    checked. Profiles: [preflight.usage.<tool>].
  --model <name>    the model of the session: agy checks only its pool
                    (without --model: the Gemini pool, the agy default)
  --no-report       do not contact the broker: no token, pause or hold check
";

/// The level of a READY result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Full,
    ReviewOnly,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Level::Full => "full",
            Level::ReviewOnly => "review-only",
        }
    }
}

/// One preflight result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Ready(Level),
    Wait { reason: String, retry: Option<u64> },
}

impl Outcome {
    /// A WAIT with a clean reason (see [`clean_reason`]).
    pub fn wait(reason: &str, retry: Option<u64>) -> Outcome {
        Outcome::Wait {
            reason: clean_reason(reason),
            retry: retry.filter(|r| (1..=MAX_RETRY).contains(r)),
        }
    }

    /// The one-line form.
    pub fn line(&self) -> String {
        match self {
            Outcome::Ready(level) => format!("READY {}", level.word()),
            Outcome::Wait {
                reason,
                retry: None,
            } => format!("WAIT {reason}"),
            Outcome::Wait {
                reason,
                retry: Some(retry),
            } => format!("WAIT {reason} retry={retry}"),
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Outcome::Ready(Level::Full) => EXIT_READY_FULL,
            Outcome::Ready(Level::ReviewOnly) => EXIT_READY_REVIEW,
            Outcome::Wait { .. } => EXIT_WAIT,
        }
    }

    /// The report body of the broker route.
    pub fn report(&self) -> Value {
        match self {
            Outcome::Ready(level) => json!({"result": "ready", "level": level.word()}),
            Outcome::Wait { reason, retry } => {
                json!({"result": "wait", "reason": reason, "retry": retry})
            }
        }
    }
}

/// One line for the console and the broker: no control character, at most
/// [`MAX_REASON`] characters (Unicode code points, as the broker counts them), never a token.
pub fn clean_reason(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut reason: String = flat.trim().chars().take(MAX_REASON).collect();
    reason.truncate(reason.trim_end().len());
    if message::contains_token(&reason) {
        return "the reason held a token; it is not shown".into();
    }
    if reason.is_empty() {
        "no reason given".into()
    } else {
        reason
    }
}

/// Read one result line: `READY full`, `READY review-only`, `READY` (full),
/// or `WAIT <reason> [retry=<seconds>]`.
pub fn parse_line(line: &str) -> Option<Outcome> {
    let line = line.trim();
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim();
    match word {
        "READY" => match rest {
            "" | "full" => Some(Outcome::Ready(Level::Full)),
            "review-only" => Some(Outcome::Ready(Level::ReviewOnly)),
            _ => None,
        },
        "WAIT" => {
            let (reason, retry) = match rest.rsplit_once(' ').unwrap_or(("", rest)) {
                (head, tail) if tail.starts_with("retry=") => {
                    (head, Some(tail["retry=".len()..].parse::<u64>().ok()?))
                }
                _ => (rest, None),
            };
            Some(Outcome::wait(reason, retry))
        }
        _ => None,
    }
}

/// The first WAIT wins; else READY review-only wins over READY full.
pub fn combine(results: &[Outcome]) -> Outcome {
    if let Some(wait) = results.iter().find(|r| matches!(r, Outcome::Wait { .. })) {
        return wait.clone();
    }
    if results.contains(&Outcome::Ready(Level::ReviewOnly)) {
        Outcome::Ready(Level::ReviewOnly)
    } else {
        Outcome::Ready(Level::Full)
    }
}

fn default_min_disk_gb() -> f64 {
    5.0
}
fn default_min_memory_mb() -> u64 {
    512
}
fn default_max_swap_percent() -> f64 {
    90.0
}

/// The `[preflight]` table of config.toml. Each limit has a default.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    #[serde(default = "default_min_disk_gb")]
    pub min_disk_gb: f64,
    /// The highest 1-minute load average. The default is 2 for each CPU.
    #[serde(default)]
    pub max_load: Option<f64>,
    #[serde(default = "default_min_memory_mb")]
    pub min_memory_mb: u64,
    #[serde(default = "default_max_swap_percent")]
    pub max_swap_percent: f64,
    /// Each one must run with `--version`.
    #[serde(default)]
    pub binaries: Vec<String>,
    /// Check `gh auth status`.
    #[serde(default)]
    pub gh_login: bool,
    /// The usage profiles (#286).
    #[serde(default)]
    pub usage: UsageTable,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            min_disk_gb: default_min_disk_gb(),
            max_load: None,
            min_memory_mb: default_min_memory_mb(),
            max_swap_percent: default_max_swap_percent(),
            binaries: Vec::new(),
            gh_login: false,
            usage: UsageTable::default(),
        }
    }
}

/// The preflight key of config.toml. `settings` refuses an unknown key, so it
/// lists this key too.
#[derive(Debug, Default, Deserialize)]
struct PreflightFile {
    /// Removed in #286. Still read, so that an old hook refuses visibly.
    preflight_hook: Option<toml::Value>,
    #[serde(default)]
    preflight: Limits,
}

/// Read the limits from `<home>/config.toml`. A missing file gives the defaults.
pub fn load_config(home: &Path) -> Result<Limits, CoorError> {
    let path = home.join(settings::CONFIG_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => {
            return Err(CoorError::Config(format!(
                "cannot read {}: {err}",
                path.display()
            )))
        }
    };
    let file: PreflightFile = toml::from_str(&text).map_err(|err| {
        CoorError::Config(format!(
            "{} is not valid: {}",
            path.display(),
            err.message()
        ))
    })?;
    if file.preflight_hook.is_some() {
        return Err(CoorError::Config(format!(
            "{}: preflight_hook was removed; the usage check is built in (coor preflight --tool)",
            path.display()
        )));
    }
    file.preflight
        .usage
        .check()
        .map_err(|why| CoorError::Config(format!("{}: [preflight.usage] {why}", path.display())))?;
    Ok(file.preflight)
}

/// The broker answer as a result. A missing route (an older broker) keeps the local result.
pub fn broker_outcome(
    answer: Result<Value, CoorError>,
    local: &Outcome,
) -> Result<Outcome, CoorError> {
    let value = match answer {
        Ok(value) => value,
        Err(CoorError::Refused {
            status: 401 | 403, ..
        }) => return Ok(Outcome::wait("coor token refused", None)),
        Err(CoorError::Refused { status: 404, .. }) => {
            eprintln!("preflight: the broker does not store preflight results; update the broker");
            return Ok(local.clone());
        }
        Err(CoorError::Refused { status: 400, .. }) => {
            return Err(CoorError::Protocol(
                "the broker refused the preflight report".into(),
            ))
        }
        Err(CoorError::Config(_)) => {
            return Ok(Outcome::wait("no coor token for the channel", None))
        }
        Err(_) => return Ok(Outcome::wait("broker unreachable", Some(60))),
    };
    let bad = || CoorError::Protocol("the preflight answer has invalid data".into());
    match (
        value.get("result").and_then(Value::as_str),
        value.get("level").and_then(Value::as_str),
    ) {
        (Some("ready"), Some("full")) => Ok(Outcome::Ready(Level::Full)),
        (Some("ready"), Some("review-only")) => Ok(Outcome::Ready(Level::ReviewOnly)),
        (Some("wait"), _) => {
            let reason = value
                .get("reason")
                .and_then(Value::as_str)
                .ok_or_else(bad)?;
            Ok(Outcome::wait(
                reason,
                value.get("retry").and_then(Value::as_u64),
            ))
        }
        _ => Err(bad()),
    }
}

fn show(check: &Check) {
    let state = match check.outcome {
        Outcome::Wait { .. } => "WAIT",
        Outcome::Ready(_) => "ok",
    };
    eprintln!("preflight: {:<8} {state} ({})", check.name, check.detail);
}

/// Run the checks, report to the broker and print the result line. The answer is the exit code.
pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<u8, CoorError> {
    let mut flags = settings::Overrides::default();
    let (mut help, mut report) = (false, true);
    let (mut tool, mut model) = (None, None);
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let Word::Option(name, inline) = word else {
            return Err(CoorError::Usage(
                "coor preflight takes no positional argument".into(),
            ));
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                help = true;
            }
            "no-report" => {
                no_value(&name, &inline)?;
                report = false;
            }
            "tool" => tool = Some(Tool::from_flag(&words.value(&name, inline)?)?),
            "model" => model = Some(words.value(&name, inline)?),
            _ if settings_option(&mut flags, &mut words, &name, inline)? => {}
            _ => return Err(unknown("preflight", &name)),
        }
    }
    if help {
        print!("{USAGE}\n{SETTINGS_USAGE}");
        return Ok(0);
    }
    // The settings of the broker report are checked first: a bad value stops before any check runs.
    let broker = if report {
        Some(settings::load(&flags, env)?)
    } else {
        None
    };
    let home = settings::home_dir(&flags, env)?;
    let limits = load_config(&home)?;
    let mut results = Vec::new();
    for check in builtin_checks(&limits) {
        show(&check);
        results.push(check.outcome);
    }
    let mut outcome = combine(&results);
    // A host that must wait does not run the usage command.
    let (check, note) = match outcome {
        Outcome::Ready(_) => tool_usage_note(&limits.usage, tool, model.as_deref(), env),
        Outcome::Wait { .. } => (None, None),
    };
    if let Some(check) = check {
        show(&check);
        outcome = combine(&[outcome, check.outcome]);
    }
    if let Some(settings) = &broker {
        outcome = report_to_broker(settings, &outcome)?;
    }
    // Issue #364: the host snapshot of this agent reads the usage of its own tool from this record.
    let own = broker.or_else(|| settings::load(&flags, env).ok());
    crate::host::save_preflight(&home, own.as_ref(), &outcome, note.as_ref());
    println!("{}", outcome.line());
    Ok(outcome.exit_code())
}

/// The reason of a WAIT, `None` for a READY.
pub fn wait_reason(outcome: &Outcome) -> Option<&str> {
    match outcome {
        Outcome::Wait { reason, .. } => Some(reason),
        Outcome::Ready(_) => None,
    }
}

/// Send the result to the broker and read the final result. Issue #268: when the broker accepted the report,
/// the final result also sets the agent status (`waiting` on a WAIT; a READY clears only `waiting`). A failed
/// status change is one diagnostic line: the result and the exit code stay.
fn report_to_broker(settings: &settings::Settings, local: &Outcome) -> Result<Outcome, CoorError> {
    let token = match credentials::load_channel(&settings.home, &settings.channel) {
        Ok(token) => token,
        Err(err) => return broker_outcome(Err(err), local),
    };
    let client = http::Client::new(&settings.endpoint, &settings.channel, &token);
    let answer = client.post_json("preflight", &local.report());
    let accepted = answer.is_ok();
    let outcome = broker_outcome(answer, local)?;
    if accepted {
        if let Some(line) = crate::status::report_preflight(&client, wait_reason(&outcome)) {
            eprintln!("preflight: {line}");
        }
    }
    Ok(outcome)
}
