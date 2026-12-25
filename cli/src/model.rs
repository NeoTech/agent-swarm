//! `coor model` (NeoTech/agent-swarm#355): the endpoint check of a local model, the per-model and per-role summary and the tally events; wire format in docs/protocol.md, section 28.

use std::fmt::Write as _;
use std::io::Write;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::model_check;
use crate::{credentials, http, settings};

pub const USAGE: &str = "\
Usage: coor model check [settings]
       coor model summary [--json] [--jq <expression>] [settings]
       coor model record <event> --role <role> [--count <n>] [settings]

check    check the endpoint of the [model] table in config.toml: the TCP port,
         then GET /v1/models must list the model id. Exit 0 when up, 20 when
         down. No broker request.
summary  the model of each agent and the counts per model id and role.
         --json prints the broker answer; --jq <expression> filters it (it
         implies --json). Only summary takes --jq.
record   add <event> for the model of this agent: task, pr, finding, rework
         or contradicted. --role is a lowercase name; give the lease kind
         (work, review, ...) so it shares the row of the task counts.
         --count is 1 to 100 (default 1). coor preflight registers the model.

config.toml:
  [model]
  class = \"local\"            # or \"hosted\" (no endpoint)
  id = \"qwen3-35b-a3b\"       # the id that /v1/models lists
  endpoint = \"10.0.0.5:8000\" # host:port only: never a user, password or token
  timeout = 5                # seconds, 1 to 60

credentials (mode 0600), only when the model server needs an API key:
  model_key = \"...\"          # sent to the model endpoint only, never to the broker
";

const EVENTS: [&str; 5] = ["task", "pr", "finding", "rework", "contradicted"];

/// The model of one stream in the presence answer (`coor who`).
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct PresenceModel {
    pub class: String,
    pub id: String,
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub endpoint_state: Option<String>,
    #[serde(default)]
    pub endpoint_reason: Option<String>,
}

fn printable(text: &str) -> bool {
    !text.is_empty() && text.len() <= 300 && !text.chars().any(char::is_control)
}

impl PresenceModel {
    /// True when each field has a known value: the text goes to a terminal.
    pub fn valid(&self) -> bool {
        matches!(self.class.as_str(), "hosted" | "local")
            && printable(&self.id)
            && self.endpoint.as_deref().is_none_or(printable)
            && self
                .endpoint_state
                .as_deref()
                .is_none_or(|s| matches!(s, "up" | "down"))
            && self.endpoint_reason.as_deref().is_none_or(printable)
    }

    /// One line: `model: local <id> · endpoint down: <host:port> <reason>`.
    pub fn line(&self) -> String {
        let endpoint = self.endpoint.as_deref().unwrap_or("?");
        match self.endpoint_state.as_deref() {
            Some("down") => format!(
                "model: {} {} · endpoint down: {endpoint} {}",
                self.class,
                self.id,
                self.endpoint_reason.as_deref().unwrap_or("unknown")
            ),
            Some(_) => format!(
                "model: {} {} · endpoint up: {endpoint}",
                self.class, self.id
            ),
            None => format!("model: {} {}", self.class, self.id),
        }
    }
}

/// Parse `coor model` and run it. The answer is the exit code.
pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> Result<u8, CoorError> {
    let mut flags = settings::Overrides::default();
    let (mut help, mut json_out) = (false, false);
    let (mut role, mut count, mut jq) = (None, None, None);
    let mut plain = Vec::new();
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Option(name, inline) => (name, inline),
            Word::Plain(text) => {
                plain.push(text);
                continue;
            }
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                help = true;
            }
            "json" => {
                no_value(&name, &inline)?;
                json_out = true;
            }
            "jq" => crate::jq::option(&mut jq, &mut words, inline)?,
            "role" => role = Some(words.value(&name, inline)?),
            "count" => count = Some(words.value(&name, inline)?),
            _ if settings_option(&mut flags, &mut words, &name, inline)? => {}
            _ => return Err(unknown("model", &name)),
        }
    }
    let write = |out: &mut dyn Write, text: &str| {
        out.write_all(text.as_bytes())
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))
    };
    if help || plain.is_empty() {
        write(out, &format!("{USAGE}\n{SETTINGS_USAGE}"))?;
        return Ok(if help { 0 } else { 2 });
    }
    let usage = |text: &str| Err(CoorError::Usage(text.into()));
    // #393: check prints no JSON, and record changes a count first.
    if jq.is_some() && (plain[0] != "summary" || plain.len() != 1) {
        return Err(crate::jq::only_for("coor model summary"));
    }
    match (plain[0].as_str(), plain.len()) {
        ("check", 1) => {
            let home = settings::home_dir(&flags, env)?;
            let Some(model) = model_check::load(&home)? else {
                return usage("config.toml has no [model] table: see coor model --help");
            };
            let health = model_check::health(&model);
            let mut text = format!(
                "model={} {}\n",
                if model.local { "local" } else { "hosted" },
                model.id
            );
            if let Some(endpoint) = &model.endpoint {
                text.push_str(&model_check::state_text(endpoint, &health));
                text.push('\n');
            }
            write(out, &text)?;
            Ok(if health.is_ok() {
                0
            } else {
                crate::preflight::EXIT_WAIT
            })
        }
        ("summary", 1) => {
            let answer = client(&flags, env)?.get_json("model")?;
            let text = if json_out || jq.is_some() {
                crate::jq::filter_text(jq.as_deref(), format!("{answer}\n"))?
            } else {
                summary_table(&answer)?
            };
            write(out, &text)?;
            Ok(0)
        }
        ("record", 2) => {
            let event = plain[1].as_str();
            if !EVENTS.contains(&event) {
                return usage(&format!("unknown event; use one of {}", EVENTS.join(", ")));
            }
            let Some(role) = role else {
                return usage("coor model record needs --role <role>");
            };
            let count: u64 = match count.as_deref().map(str::parse) {
                None => 1,
                Some(Ok(n)) if (1..=100).contains(&n) => n,
                Some(_) => return usage("--count must be a whole number from 1 to 100"),
            };
            let body = json!({"event": event, "role": role, "count": count});
            let answer = client(&flags, env)?.post_json("model", &body)?;
            let id = answer["model"]["id"]
                .as_str()
                .filter(|id| printable(id))
                .unwrap_or("?");
            write(
                out,
                &format!("recorded {event} x{count} for {id} as {role}\n"),
            )?;
            Ok(0)
        }
        _ => usage("coor model takes check, summary or record <event>; see coor model --help"),
    }
}

fn client(
    flags: &settings::Overrides,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<http::Client, CoorError> {
    let settings = settings::load(flags, env)?;
    // An older broker has no model route: the command says so and exits with code 3.
    crate::features::require_on(&settings.endpoint, "models")?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    Ok(http::Client::new(
        &settings.endpoint,
        &settings.channel,
        &token,
    ))
}

/// The summary as two tables: the counts per model id and role, then the model of each agent.
pub fn summary_table(answer: &Value) -> Result<String, CoorError> {
    let bad = || CoorError::Protocol("the model answer has invalid data".into());
    let rows = answer["tally"].as_array().ok_or_else(bad)?;
    let agents = answer["agents"].as_array().ok_or_else(bad)?;
    let text_of = |value: &Value| -> Result<String, CoorError> {
        value
            .as_str()
            .filter(|t| printable(t))
            .map(str::to_owned)
            .ok_or_else(bad)
    };
    let mut text = format!(
        "{:<32}  {:<6}  {:<14}  {:>5}  {:>4}  {:>7}  {:>6}  {:>12}\n",
        "MODEL", "CLASS", "ROLE", "TASK", "PR", "FINDING", "REWORK", "CONTRADICTED"
    );
    for row in rows {
        let count = |key: &str| row[key].as_u64().ok_or_else(bad);
        let _ = writeln!(
            text,
            "{:<32}  {:<6}  {:<14}  {:>5}  {:>4}  {:>7}  {:>6}  {:>12}",
            text_of(&row["model_id"])?,
            text_of(&row["model_class"])?,
            text_of(&row["role"])?,
            count("task")?,
            count("pr")?,
            count("finding")?,
            count("rework")?,
            count("contradicted")?
        );
    }
    text.push('\n');
    for agent in agents {
        let model: PresenceModel = serde_json::from_value(agent.clone()).map_err(|_| bad())?;
        if !model.valid() {
            return Err(bad());
        }
        let _ = writeln!(text, "{}  {}", text_of(&agent["agent_id"])?, model.line());
    }
    if agents.is_empty() {
        text.push_str("no agent has reported a model (coor preflight with a [model] table)\n");
    }
    Ok(text)
}
