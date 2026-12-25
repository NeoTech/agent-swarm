//! Channel presence for NeoTech/agent-swarm#63 and the agent live state of #238, using the presence route in docs/protocol.md.

use std::fmt::Write;

use serde::{Deserialize, Serialize};

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::{credentials, http, message, settings};

const USAGE: &str = "Usage: coor who [--json] [--jq <expression>] [--live] [settings]\n\nList the open streams of one channel. Use --json for JSON output.\nUse --jq to filter the JSON output (it implies --json).\nUse --live to omit agents in the gone state, as the console fleet list does.\nAn agent behind the process version has a second line.\n";

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Deserialize, Serialize)]
struct Presence {
    streams: Vec<Stream>,
    /// Issue #420: the running jobs, each with its stalled mark. An older broker does not send them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    jobs: Vec<crate::job_stall::JobRow>,
}

#[derive(Deserialize, Serialize)]
struct Stream {
    agent_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display_name: Option<String>,
    role: String,
    connected_at: Option<String>,
    last_seen: Option<String>,
    streams: u64,
    stale: Option<bool>,
    /// Issue #238: the live state of the agent. An older broker does not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state: Option<String>,
    /// Issue #275: the client version that the broker saw. An older broker does not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_version: Option<String>,
    /// Issue #532: `pinned_version` of the agent. An older client or broker sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pinned_version: Option<String>,
    /// Issue #355: the model and endpoint state of the last preflight report. An older broker does not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<crate::model::PresenceModel>,
    /// Issue #364: the label, age and stale mark of the newest host snapshot. An older broker does not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host: Option<HostMark>,
    /// Issue #387: a session with a watch file that did not grow within the stall limit. An older broker does not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stalled: Option<bool>,
    /// Issue #517: the process version this agent recorded, and true when it is behind the channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    process_read: Option<i64>,
    #[serde(default, skip_serializing_if = "is_false")]
    process_behind: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    process_version: Option<i64>,
    /// Issue #463: `monitor`, `wrap` or `agent-run`. An older client or broker sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_kind: Option<String>,
    /// Issue #463: the tool profile and the nudge switch of a `wrap` stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wrap: Option<WrapMark>,
    /// Issue #522: the deny policy version of a `wrap` stream, or `none` for a tool with no
    /// rules. An older client or broker sends none of the two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    deny_policy: Option<String>,
}

/// The wrap fields of a presence stream (#463). Display only.
#[derive(Deserialize, Serialize)]
struct WrapMark {
    #[serde(default)]
    tool: Option<String>,
    #[serde(default)]
    nudges: Option<bool>,
}

/// The host mark of a presence stream (#364): an opaque label and the age of the snapshot.
#[derive(Deserialize, Serialize)]
struct HostMark {
    host: String,
    age_ms: u64,
    stale: bool,
}

impl HostMark {
    /// `lab-1`, or `lab-1 (stale, 42 min)`: an old snapshot never reads as current.
    fn label(&self) -> String {
        if self.stale {
            format!("{} (stale, {} min)", self.host, self.age_ms / 60_000)
        } else {
            self.host.clone()
        }
    }
}

impl Stream {
    /// The live state of the agent; for an older broker, from the stale mark of the stream.
    fn agent_state(&self) -> &str {
        // A gone agent is not stalled: `--live` still hides it.
        if self.stalled == Some(true) && self.state.as_deref() != Some("gone") {
            return "stalled";
        }
        match (self.state.as_deref(), self.stale) {
            (Some(state), _) => state,
            (None, Some(true)) => "gone",
            (None, Some(false)) => "live",
            (None, None) => "unknown",
        }
    }
    /// Issue #463: the CLIENT column; `unknown` for an older client or broker.
    /// The value is display only: a kind of a newer broker shows as `unknown`, and a tool name
    /// that is not a profile name of today shows as `other`, so no value stops `coor who`.
    fn client(&self) -> String {
        let wrap = self.wrap.as_ref();
        let tool = wrap.and_then(|mark| mark.tool.as_deref()).map(|tool| {
            if crate::client_kind::is_tool_name(tool) {
                tool
            } else {
                "other"
            }
        });
        let label = crate::client_kind::label(
            self.client_kind.as_deref(),
            tool,
            wrap.and_then(|mark| mark.nudges),
        );
        // Issue #522: a value with a different form is never printed.
        let deny = self
            .deny_policy
            .as_deref()
            .filter(|deny| *deny == "none" || crate::client_kind::is_deny_version(deny));
        match (deny, label.strip_suffix(')')) {
            (Some(deny), Some(open)) => format!("{open}, deny {deny})"),
            _ => label,
        }
    }
    fn label(&self) -> String {
        self.display_name
            .as_ref()
            .map(|name| format!("{name} [{}]", self.agent_id))
            .unwrap_or_else(|| self.agent_id.clone())
    }
    fn valid(&self) -> bool {
        self.display_name.as_ref().is_none_or(|name| {
            !name.is_empty() && name.len() <= 512 && !name.chars().any(char::is_control)
        }) && message::is_agent_id(&self.agent_id)
            && matches!(
                self.role.as_str(),
                "reader"
                    | "sender"
                    | "worker"
                    | "coordinator"
                    | "admin"
                    | "channel-admin"
                    | "bridge"
                    | "console"
            )
            && self
                .client_version
                .as_deref()
                .is_none_or(|v| v.is_empty() || crate::version_mark::printable(v))
            && self
                .model
                .as_ref()
                .is_none_or(crate::model::PresenceModel::valid)
            && self.streams > 0
            && self
                .host
                .as_ref()
                .is_none_or(|mark| crate::host::is_label(&mark.host))
            && self
                .state
                .as_deref()
                .is_none_or(|state| matches!(state, "live" | "idle" | "gone"))
            && [&self.connected_at, &self.last_seen]
                .into_iter()
                .flatten()
                .all(|time| {
                    time.len() == 24
                        && time.as_bytes()[10] == b'T'
                        && time.ends_with('Z')
                        && crate::pick_issue::parse_time(time).is_some()
                })
    }
}

/// Read and format the channel presence.
pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let mut flags = settings::Overrides::default();
    let mut help = false;
    let mut json = false;
    let mut live = false;
    let mut jq_text = None;
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let Word::Option(name, inline) = word else {
            return Err(CoorError::Usage(
                "coor who takes no positional argument".into(),
            ));
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                help = true;
            }
            "json" => {
                no_value(&name, &inline)?;
                json = true;
            }
            "live" => {
                no_value(&name, &inline)?;
                live = true;
            }
            "jq" => crate::jq::option(&mut jq_text, &mut words, inline)?,
            _ => {
                if !settings_option(&mut flags, &mut words, &name, inline)? {
                    return Err(unknown("who", &name));
                }
            }
        }
    }
    if help {
        return Ok(format!(
            "{USAGE}\n{}\n{SETTINGS_USAGE}",
            crate::jq::JQ_USAGE
        ));
    }
    // A bad expression stops the command before it reads a file or sends a request.
    let jq = jq_text.as_deref().map(crate::jq::Jq::compile).transpose()?;

    let settings = settings::load(&flags, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let answer =
        http::Client::new(&settings.endpoint, &settings.channel, &token).get_json("presence")?;
    let invalid = || CoorError::Protocol("the presence response has invalid stream data".into());
    let mut presence = checked(answer)?;
    if live {
        presence
            .streams
            .retain(|stream| stream.agent_state() != "gone");
    }
    if let Some(jq) = jq {
        let value = serde_json::to_value(&presence).map_err(|_| invalid())?;
        return jq.render(&value);
    }
    if json {
        let text = serde_json::to_string(&presence).map_err(|_| invalid())?;
        return Ok(format!("{text}\n"));
    }
    // Issue #275: the update target is the broker version, as in the web console.
    // No client version: each row is `unknown`, so skip the health request.
    let health = presence
        .streams
        .iter()
        .any(|stream| stream.client_version.is_some())
        .then(|| {
            http::health(&settings.endpoint)
                .map_err(|error| eprintln!("coor who: no update marks: {error}"))
                .ok()
        })
        .flatten();
    let target = health.as_ref().and_then(crate::version_mark::target);
    let streams = table(&presence.streams, target)?;
    Ok(streams + &crate::job_stall::table(&presence.jobs))
}

/// The presence answer, checked at the edge.
fn checked(answer: serde_json::Value) -> Result<Presence, CoorError> {
    let invalid = || CoorError::Protocol("the presence response has invalid stream data".into());
    let presence: Presence = serde_json::from_value(answer).map_err(|_| invalid())?;
    if !presence.streams.iter().all(Stream::valid)
        || !presence.jobs.iter().all(crate::job_stall::JobRow::valid)
    {
        return Err(invalid());
    }
    Ok(presence)
}

/// The agent ids that are not gone in a presence answer (the rows of
/// `coor who --live`). `coor agent new` refuses such an id (#497).
pub(crate) fn live_agents(answer: serde_json::Value) -> Result<Vec<String>, CoorError> {
    Ok(checked(answer)?
        .streams
        .into_iter()
        .filter(|stream| stream.agent_state() != "gone")
        .map(|stream| stream.agent_id)
        .collect())
}

fn table(streams: &[Stream], target: Option<&str>) -> Result<String, CoorError> {
    let width = streams
        .iter()
        .map(|stream| stream.label().chars().count())
        .fold("AGENT".len(), usize::max);
    let client_width = streams
        .iter()
        .map(|stream| stream.client().chars().count())
        .fold("CLIENT".len(), usize::max);
    // Issue #364: the HOST column only when the broker sends host marks.
    let hosts = streams.iter().any(|stream| stream.host.is_some());
    let mut text = format!(
        "{:<width$}  {:<13}  {:<24}  {:<24}  {:>7}  {:<client_width$}  {:<7}  {:<7}  {}{}\n",
        "AGENT",
        "ROLE",
        "CONNECTED_AT",
        "LAST_SEEN",
        "STREAMS",
        "CLIENT",
        "STATUS",
        "STATE",
        "VERSION",
        if hosts { "  HOST" } else { "" }
    );
    for stream in streams {
        let status = match stream.stale {
            Some(true) => "stale",
            Some(false) => "open",
            None => "unknown",
        };
        let host = match (&stream.host, hosts) {
            (Some(mark), _) => format!("  {}", mark.label()),
            (None, true) => "  -".to_owned(),
            (None, false) => String::new(),
        };
        writeln!(
            text,
            "{:<width$}  {:<13}  {:<24}  {:<24}  {:>7}  {:<client_width$}  {status:<7}  {:<7}  {}{}{host}",
            stream.label(),
            stream.role,
            stream.connected_at.as_deref().unwrap_or("-"),
            stream.last_seen.as_deref().unwrap_or("-"),
            stream.streams,
            stream.client(),
            stream.agent_state(),
            crate::version_mark::mark(stream.client_version.as_deref(), target).label,
            crate::version_mark::held(stream.pinned_version.as_deref(), target).unwrap_or_default()
        )
        .map_err(|_| CoorError::Protocol("cannot format the presence table".into()))?;
        // Issue #355: the model on its own line, so that the columns stay as they are.
        if let Some(model) = &stream.model {
            writeln!(text, "  {}", model.line())
                .map_err(|_| CoorError::Protocol("cannot format the presence table".into()))?;
        }
        if stream.process_behind {
            let read = stream
                .process_read
                .map(|n| n.to_string())
                .unwrap_or_else(|| "none".into());
            let channel = stream
                .process_version
                .map(|n| n.to_string())
                .unwrap_or_else(|| "?".into());
            writeln!(
                text,
                "  process version behind: read {read}, channel {channel}"
            )
            .map_err(|_| CoorError::Protocol("cannot format the presence table".into()))?;
        }
    }
    Ok(text)
}

#[cfg(test)]
#[path = "who_tests.rs"]
mod tests;
