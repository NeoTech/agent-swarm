//! Channel presence for NeoTech/agent-swarm#63 and the agent live state of #238, using the presence route in docs/protocol.md.

use std::fmt::Write;

use serde::{Deserialize, Serialize};

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::{credentials, http, message, settings};

const USAGE: &str = "Usage: coor who [--json] [--live] [settings]\n\nList the open streams of one channel. Use --json for JSON output.\nUse --live to omit agents in the gone state, as the console fleet list does.\n";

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
}

impl Stream {
    /// The live state of the agent; for an older broker, from the stale mark of the stream.
    fn agent_state(&self) -> &str {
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
            && self.streams > 0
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
            _ => {
                if !settings_option(&mut flags, &mut words, &name, inline)? {
                    return Err(unknown("who", &name));
                }
            }
        }
    }
    if help {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    }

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
    if json {
        let text = serde_json::to_string(&presence).map_err(|_| invalid())?;
        return Ok(format!("{text}\n"));
    }
    table(&presence.streams)
}

fn table(streams: &[Stream]) -> Result<String, CoorError> {
    let width = streams
        .iter()
        .map(|stream| stream.label().chars().count())
        .fold("AGENT".len(), usize::max);
    let mut text = format!(
        "{:<width$}  {:<13}  {:<24}  {:<24}  {:>7}  {:<7}  {}\n",
        "AGENT", "ROLE", "CONNECTED_AT", "LAST_SEEN", "STREAMS", "STATUS", "STATE"
    );
    for stream in streams {
        let status = match stream.stale {
            Some(true) => "stale",
            Some(false) => "open",
            None => "unknown",
        };
        writeln!(
            text,
            "{:<width$}  {:<13}  {:<24}  {:<24}  {:>7}  {status:<7}  {}",
            stream.label(),
            stream.role,
            stream.connected_at.as_deref().unwrap_or("-"),
            stream.last_seen.as_deref().unwrap_or("-"),
            stream.streams,
            stream.agent_state()
        )
        .map_err(|_| CoorError::Protocol("cannot format the presence table".into()))?;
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
        }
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
        let text = table(&[stream(Some("idle"), Some(false))]).unwrap();
        assert!(
            text.lines().next().unwrap().ends_with("STATUS   STATE"),
            "{text}"
        );
        assert!(
            text.lines().nth(1).unwrap().ends_with("open     idle"),
            "{text}"
        );
    }
}
