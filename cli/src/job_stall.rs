//! `coor job start|end|list` (NeoTech/agent-swarm#420), the stalled job rule built like the stalled session of #387: the log path stays on this host, `coor monitor` reads the size of the log at each heartbeat and sends the age of the last growth (never the path), and the broker decides with its own clock; POSIX `stat` metadata via std::fs, wire format in docs/protocol.md, section 26.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::channel::Channel;
use crate::error::CoorError;
use crate::http::Client;
use crate::settings::{self, Settings};
use crate::watch::{self, Tracker, DEFAULT_STALL_MIN, MAX_STALL_MIN, MIN_STALL_MIN};
use crate::{credentials, message};

/// The largest time limit of a job in minutes (7 days, the broker limit).
pub const MAX_LIMIT_MIN: u64 = 7 * 24 * 60;

/// The usage text of `coor job start`, `end` and `list`.
pub const USAGE: &str = "\
Usage: coor job start --name <name> [--log <file>] [--stall-after <min>] [--limit <min>] [settings]
       coor job end <name> [settings]
       coor job list [settings]

Register a running job (a build, a gate, a pool job) so that the broker marks
it as stalled, shows it in `coor who` and the console, and sends one notice to
its owner (the agent of this token).

  --name <name>      1 to 64 characters: a to z, 0 to 9, dot, underscore, hyphen
  --log <file>       the log of the job. `coor monitor` of this agent reports its
                     growth at each heartbeat; the path stays on this host
  --stall-after <m>  with --log: stalled when the log does not grow for <m>
                     minutes (5 to 1440, default 20)
  --limit <m>        stalled when the job runs longer than <m> minutes (1 to 10080)

A job needs --log, --limit or both. `coor job end` removes the job. A new start
with the same name replaces the old run.
";

/// One request of `coor job start|end|list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Start {
        name: String,
        log: Option<String>,
        stall_min: Option<u64>,
        limit_min: Option<u64>,
    },
    End {
        name: String,
    },
    List,
}

/// True for the words of this module; the other words of `coor job` are `run`.
pub fn is_verb(word: &str) -> bool {
    matches!(word, "start" | "end" | "list")
}

/// The name of a job: the same rule as the broker.
pub fn valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=64).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes.iter().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
}

fn minutes(name: &str, value: &str, min: u64, max: u64) -> Result<u64, CoorError> {
    value
        .parse::<u64>()
        .ok()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| {
            CoorError::Usage(format!(
                "--{name} needs a whole number of minutes from {min} to {max}"
            ))
        })
}

/// Parse the words after `coor job`. `None` means: print the help.
pub fn parse(words: &[String]) -> Result<Option<(Action, settings::Overrides)>, CoorError> {
    let usage = || CoorError::Usage(USAGE.into());
    let Some(verb) = words.first().filter(|word| is_verb(word)) else {
        return Err(usage());
    };
    let mut overrides = settings::Overrides::default();
    let (mut name, mut log, mut stall, mut limit) = (None, None, None, None);
    let mut plain = Vec::new();
    let mut options = Words::new(&words[1..]);
    while let Some(word) = options.next() {
        match word {
            Word::Plain(value) => plain.push(value),
            Word::Option(option, inline) if option == "help" => {
                no_value(&option, &inline)?;
                return Ok(None);
            }
            Word::Option(option, inline) => {
                let once = |slot: &Option<String>| match slot {
                    Some(_) => Err(CoorError::Usage(format!("--{option} was given twice"))),
                    None => Ok(()),
                };
                match option.as_str() {
                    "name" => {
                        once(&name)?;
                        name = Some(options.value(&option, inline)?);
                    }
                    "log" => {
                        once(&log)?;
                        log = Some(watch::absolute(&options.value(&option, inline)?)?);
                    }
                    "stall-after" => {
                        once(&stall)?;
                        stall = Some(options.value(&option, inline)?);
                    }
                    "limit" => {
                        once(&limit)?;
                        limit = Some(options.value(&option, inline)?);
                    }
                    _ if settings_option(
                        &mut overrides,
                        &mut options,
                        &option,
                        inline.clone(),
                    )? => {}
                    _ => return Err(unknown("job", &option)),
                }
            }
        }
    }
    let name_ok = |name: &str| {
        if valid_name(name) {
            Ok(name.to_owned())
        } else {
            Err(CoorError::Usage(
                "a job name has 1 to 64 characters: a to z, 0 to 9, dot, underscore, hyphen".into(),
            ))
        }
    };
    let action = match (verb.as_str(), plain.as_slice()) {
        ("start", []) => {
            let name = name_ok(name.as_deref().ok_or_else(usage)?)?;
            let limit_min = limit
                .as_deref()
                .map(|v| minutes("limit", v, 1, MAX_LIMIT_MIN))
                .transpose()?;
            let stall_min = match (&log, stall.as_deref()) {
                (None, Some(_)) => {
                    return Err(CoorError::Usage("--stall-after needs --log".into()))
                }
                (None, None) => None,
                (Some(_), None) => Some(DEFAULT_STALL_MIN),
                (Some(_), Some(v)) => {
                    Some(minutes("stall-after", v, MIN_STALL_MIN, MAX_STALL_MIN)?)
                }
            };
            if stall_min.is_none() && limit_min.is_none() {
                return Err(CoorError::Usage(
                    "a job needs --log (a log to watch), --limit, or both".into(),
                ));
            }
            Action::Start {
                name,
                log,
                stall_min,
                limit_min,
            }
        }
        ("end", [one]) if name.is_none() && log.is_none() && stall.is_none() && limit.is_none() => {
            Action::End {
                name: name_ok(one)?,
            }
        }
        ("list", []) if name.is_none() && log.is_none() && stall.is_none() && limit.is_none() => {
            Action::List
        }
        _ => return Err(usage()),
    };
    Ok(Some((action, overrides)))
}

/// The body of the start request: no path, only the name and the two limits.
pub fn start_body(name: &str, stall_min: Option<u64>, limit_min: Option<u64>) -> Value {
    let mut body = json!({"op": "job_start", "name": name});
    if let Some(minutes) = stall_min {
        body["stall_min"] = json!(minutes);
    }
    if let Some(minutes) = limit_min {
        body["limit_min"] = json!(minutes);
    }
    body
}

/// The folder of the log records of one agent on one channel. The paths never leave this host.
pub fn record_dir(home: &Path, channel: &Channel, agent: &str) -> PathBuf {
    home.join("jobwatch")
        .join(channel.key().replacen('/', ".", 1))
        .join(agent)
}

fn record_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.txt"))
}

/// A running job in the presence answer. An older broker sends none.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct JobRow {
    pub owner: String,
    pub name: String,
    pub started_at: String,
    #[serde(default)]
    pub progress_at: Option<String>,
    #[serde(default)]
    pub stall_min: Option<u64>,
    #[serde(default)]
    pub limit_min: Option<u64>,
    pub stalled: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

impl JobRow {
    /// The state column: `running`, or `stalled` with the trigger.
    pub fn state(&self) -> &'static str {
        match (self.stalled, self.reason.as_deref()) {
            (false, _) => "running",
            (true, Some("over_time")) => "stalled (over time)",
            (true, _) => "stalled (no growth)",
        }
    }
    /// A row of a broker that is out of line is refused, as a bad stream row is.
    pub fn valid(&self) -> bool {
        message::is_agent_id(&self.owner)
            && valid_name(&self.name)
            && self.started_at.len() <= 40
            && !self.started_at.chars().any(char::is_control)
            && self.stalled == self.reason.is_some()
            && self
                .reason
                .as_deref()
                .is_none_or(|r| matches!(r, "no_growth" | "over_time"))
    }
}

/// The jobs table of `coor who` and `coor job list`; empty text without a job.
pub fn table(jobs: &[JobRow]) -> String {
    if jobs.is_empty() {
        return String::new();
    }
    let width =
        |f: fn(&JobRow) -> usize, head: &str| jobs.iter().map(f).fold(head.len(), usize::max);
    let owner = width(|j| j.owner.len(), "OWNER");
    let name = width(|j| j.name.len(), "JOB");
    let state = width(|j| j.state().len(), "STATE");
    let mut text = format!(
        "\n{:<owner$}  {:<name$}  {:<state$}  {:<24}  {:>5}  {:>5}\n",
        "OWNER", "JOB", "STATE", "STARTED_AT", "STALL", "LIMIT"
    );
    let min = |m: Option<u64>| m.map_or("-".to_owned(), |m| m.to_string());
    for job in jobs {
        let _ = writeln!(
            text,
            "{:<owner$}  {:<name$}  {:<state$}  {:<24}  {:>5}  {:>5}",
            job.owner,
            job.name,
            job.state(),
            job.started_at,
            min(job.stall_min),
            min(job.limit_min)
        );
    }
    text
}

/// The log progress of the jobs of one monitor: one tracker for each job name.
#[derive(Debug, Default)]
pub struct JobWatch {
    trackers: HashMap<String, Tracker>,
}

impl JobWatch {
    /// The progress bodies for the records in `dir`, one for each job whose log can be read. A job with a
    /// missing log sends none, so the broker keeps the old progress and the job stalls after its limit.
    pub fn reports(&mut self, dir: &Path, now: SystemTime) -> Vec<Value> {
        let mut records = BTreeMap::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let file = entry.file_name();
            let Some(name) = file.to_str().and_then(|f| f.strip_suffix(".txt")) else {
                continue;
            };
            if valid_name(name) {
                records.insert(name.to_owned(), entry.path());
            }
        }
        // A job that has no record any more starts again from nothing if it is registered again.
        self.trackers.retain(|name, _| records.contains_key(name));
        let mut bodies = Vec::new();
        for (name, record) in records {
            let Some(log) = watch::load(&record) else {
                continue;
            };
            let Some((size, mtime)) = watch::read(&log) else {
                continue;
            };
            let age = self
                .trackers
                .entry(name.clone())
                .or_default()
                .observe(&log, size, mtime, now);
            bodies.push(
                json!({"op": "job_progress", "name": name, "age_s": age.as_secs().min(86_400)}),
            );
        }
        bodies
    }

    /// The progress reports at a heartbeat. A failure is a note, never an error. The note has no path.
    pub fn beat(
        &mut self,
        client: &Client,
        settings: &Settings,
        now: SystemTime,
    ) -> Option<String> {
        let agent = settings.agent_id.as_deref()?;
        let dir = record_dir(&settings.home, &settings.channel, agent);
        let mut note = None;
        for body in self.reports(&dir, now) {
            if let Err(err) = client.post_json("status", &body) {
                note.get_or_insert_with(|| format!("could not send the job progress: {err}"));
            }
        }
        note
    }
}

/// Run `coor job start`, `end` or `list`.
pub fn run(words: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let Some((action, overrides)) = parse(words)? else {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    };
    let settings = settings::load(&overrides, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel)?;
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    let dir = settings
        .agent_id
        .as_deref()
        .map(|agent| record_dir(&settings.home, &settings.channel, agent));
    match action {
        Action::Start {
            name,
            log,
            stall_min,
            limit_min,
        } => {
            let dir = match (&log, dir) {
                (Some(_), None) => {
                    return Err(CoorError::Config(
                        "--log needs an agent id: `coor monitor` sends the progress of the log"
                            .into(),
                    ))
                }
                (_, dir) => dir,
            };
            client.post_json("status", &start_body(&name, stall_min, limit_min))?;
            if let Some(dir) = dir {
                let record = record_path(&dir, &name);
                match &log {
                    Some(file) => {
                        std::fs::create_dir_all(&dir).map_err(|err| {
                            CoorError::Io(format!("cannot make {}: {err}", dir.display()))
                        })?;
                        watch::save(&record, file)?;
                    }
                    None => watch::forget(&record)?,
                }
            }
            Ok(format!("Job {name} started.\n"))
        }
        Action::End { name } => {
            let answer = client.post_json("status", &json!({"op": "job_end", "name": name}))?;
            if let Some(dir) = dir {
                watch::forget(&record_path(&dir, &name))?;
            }
            Ok(if answer["ended"].as_bool() == Some(false) {
                format!("Job {name} was not running.\n")
            } else {
                format!("Job {name} ended.\n")
            })
        }
        Action::List => {
            let answer = client.get_json("presence")?;
            let jobs: Vec<JobRow> =
                serde_json::from_value(answer["jobs"].clone()).unwrap_or_default();
            if !jobs.iter().all(JobRow::valid) {
                return Err(CoorError::Protocol(
                    "the presence response has invalid job data".into(),
                ));
            }
            Ok(if jobs.is_empty() {
                "No running job.\n".into()
            } else {
                table(&jobs).trim_start_matches('\n').to_owned()
            })
        }
    }
}

#[cfg(test)]
#[path = "job_stall_tests.rs"]
mod tests;
