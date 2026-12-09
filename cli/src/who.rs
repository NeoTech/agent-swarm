//! Channel presence for NeoTech/agent-swarm#63 and the agent live state of #238, using the presence route in docs/protocol.md.

use std::fmt::Write;

use serde::{Deserialize, Serialize};

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::{credentials, http, message, settings};

const USAGE: &str = "Usage: coor who [--json] [--jq <expression>] [--live] [settings]\n\nList the open streams of one channel. Use --json for JSON output.\nUse --jq to filter the JSON output (it implies --json).\nUse --live to omit agents in the gone state, as the console fleet list does.\n";

#[derive(Deserialize, Serialize)]
struct Presence {
    streams: Vec<Stream>,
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
    /// Issue #355: the model and endpoint state of the last preflight report. An older broker does not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<crate::model::PresenceModel>,
    /// Issue #364: the label, age and stale mark of the newest host snapshot. An older broker does not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host: Option<HostMark>,
    /// Issue #387: a session with a watch file that did not grow within the stall limit. An older broker does not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stalled: Option<bool>,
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
    let token = credentials::load_channel(&settings.home, &settings.channel)?;
    let answer =
        http::Client::new(&settings.endpoint, &settings.channel, &token).get_json("presence")?;
    let invalid = || CoorError::Protocol("the presence response has invalid stream data".into());
    let mut presence: Presence = serde_json::from_value(answer).map_err(|_| invalid())?;
    if !presence.streams.iter().all(Stream::valid) {
        return Err(invalid());
    }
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
    table(&presence.streams, target)
}

fn table(streams: &[Stream], target: Option<&str>) -> Result<String, CoorError> {
    let width = streams
        .iter()
        .map(|stream| stream.label().chars().count())
        .fold("AGENT".len(), usize::max);
    // Issue #364: the HOST column only when the broker sends host marks.
    let hosts = streams.iter().any(|stream| stream.host.is_some());
    let mut text = format!(
        "{:<width$}  {:<13}  {:<24}  {:<24}  {:>7}  {:<7}  {:<7}  {}{}\n",
        "AGENT",
        "ROLE",
        "CONNECTED_AT",
        "LAST_SEEN",
        "STREAMS",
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
            "{:<width$}  {:<13}  {:<24}  {:<24}  {:>7}  {status:<7}  {:<7}  {}{host}",
            stream.label(),
            stream.role,
            stream.connected_at.as_deref().unwrap_or("-"),
            stream.last_seen.as_deref().unwrap_or("-"),
            stream.streams,
            stream.agent_state(),
            crate::version_mark::mark(stream.client_version.as_deref(), target).label
        )
        .map_err(|_| CoorError::Protocol("cannot format the presence table".into()))?;
        // Issue #355: the model on its own line, so that the columns stay as they are.
        if let Some(model) = &stream.model {
            writeln!(text, "  {}", model.line())
                .map_err(|_| CoorError::Protocol("cannot format the presence table".into()))?;
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(state: Option<&str>, stale: Option<bool>) -> Stream {
        Stream {
            agent_id: "agent-one".into(),
            display_name: None,
            role: "worker".into(),
            connected_at: None,
            last_seen: None,
            streams: 1,
            stale,
            state: state.map(str::to_owned),
            client_version: None,
            model: None,
            host: None,
            stalled: None,
        }
    }

    // Issue #387: a stalled session reads `stalled` in the STATE column; an older broker sends no field.
    #[test]
    fn stalled_session_shows_in_the_state_column() {
        let mut stuck = stream(Some("live"), Some(false));
        stuck.stalled = Some(true);
        assert_eq!(stuck.agent_state(), "stalled");
        let mut gone = stream(Some("gone"), Some(false));
        gone.stalled = Some(true);
        assert_eq!(gone.agent_state(), "gone");
        let mut fine = stream(Some("live"), Some(false));
        fine.stalled = Some(false);
        assert_eq!(fine.agent_state(), "live");
        assert_eq!(stream(Some("live"), Some(false)).agent_state(), "live");
        let text = table(&[stuck], None).unwrap();
        assert!(text.lines().nth(1).unwrap().contains("stalled"), "{text}");
        let parsed: Presence = serde_json::from_str(
            r#"{"streams":[{"agent_id":"agent-one","role":"worker","connected_at":null,"last_seen":null,"streams":1,"stale":false,"state":"live","stalled":true}]}"#,
        )
        .unwrap();
        assert_eq!(parsed.streams[0].agent_state(), "stalled");
    }

    // Issue #364: the HOST column marks an old snapshot as stale; without host marks there is no column.
    #[test]
    fn host_column_marks_a_stale_snapshot() {
        let mut fresh = stream(Some("live"), Some(false));
        fresh.host = Some(HostMark {
            host: "lab-1".into(),
            age_ms: 60_000,
            stale: false,
        });
        let mut old = stream(Some("idle"), Some(false));
        old.host = Some(HostMark {
            host: "lab-2".into(),
            age_ms: 42 * 60_000,
            stale: true,
        });
        let none = stream(Some("live"), Some(false));
        let text = table(&[fresh, old, none], None).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].ends_with("VERSION  HOST"), "{text}");
        assert!(lines[1].ends_with("unknown  lab-1"), "{text}");
        assert!(
            lines[2].ends_with("unknown  lab-2 (stale, 42 min)"),
            "{text}"
        );
        assert!(lines[3].ends_with("unknown  -"), "{text}");
        let plain = table(&[stream(Some("live"), Some(false))], None).unwrap();
        assert!(!plain.contains("HOST"), "{plain}");
        // A host mark that is not an opaque label is refused.
        let mut bad = stream(None, None);
        bad.host = Some(HostMark {
            host: "box.example.com".into(),
            age_ms: 0,
            stale: false,
        });
        assert!(!bad.valid());
    }

    // Issue #238: the state of the broker wins; an older broker gives it from the stale mark.
    #[test]
    fn agent_state_uses_the_broker_state_and_falls_back_to_stale() {
        assert_eq!(stream(Some("idle"), Some(false)).agent_state(), "idle");
        assert_eq!(stream(Some("gone"), Some(false)).agent_state(), "gone");
        assert_eq!(stream(None, Some(true)).agent_state(), "gone");
        assert_eq!(stream(None, Some(false)).agent_state(), "live");
        assert_eq!(stream(None, None).agent_state(), "unknown");
        assert!(stream(Some("live"), None).valid());
        assert!(!stream(Some("asleep"), None).valid());
        let text = table(&[stream(Some("idle"), Some(false))], None).unwrap();
        assert!(
            text.lines()
                .next()
                .unwrap()
                .ends_with("STATUS   STATE    VERSION"),
            "{text}"
        );
        assert!(
            text.lines()
                .nth(1)
                .unwrap()
                .ends_with("open     idle     unknown"),
            "{text}"
        );
    }

    // Issue #275: the VERSION column has the marks of the web console against the broker version.
    #[test]
    fn version_column_marks_an_outdated_client() {
        let mut old = stream(Some("live"), Some(false));
        old.client_version = Some("0.1.0".into());
        let mut dev = stream(Some("live"), Some(false));
        dev.client_version = Some("0.2.1-dev.3+abc1234".into());
        let text = table(&[old, dev], Some("0.2.0")).unwrap();
        assert!(
            text.lines()
                .nth(1)
                .unwrap()
                .ends_with("live     update: v0.1.0 → v0.2.0"),
            "{text}"
        );
        assert!(
            text.lines().nth(2).unwrap().ends_with("live     dev"),
            "{text}"
        );
        let mut bad = stream(None, None);
        bad.client_version = Some("1.2.3\u{1b}[2J".into());
        assert!(!bad.valid());
    }
}
