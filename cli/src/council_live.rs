//! The broker of a real `coor council` command (NeoTech/agent-swarm#413): the identity, presence and replay routes and `coor send` (docs/protocol.md, sections 4 and 5).

use serde_json::Value;

use super::{view, Broker, PAGE, WINDOW};
use crate::council_state::{self as state, Line};
use crate::credentials::Token;
use crate::error::CoorError;
use crate::http::Client;
use crate::send::{self, SendOptions};
use crate::settings::Settings;
use crate::{message, pick_issue};

/// The broker of a real command.
pub(super) struct Live<'a> {
    pub(super) client: Client,
    pub(super) settings: &'a Settings,
    pub(super) token: &'a Token,
}

impl Live<'_> {
    /// The messages after `after` up to `end`, in order, and true when the
    /// broker deleted some of them.
    fn messages(&self, after: u64, end: u64) -> Result<(Vec<Value>, bool), CoorError> {
        let (mut at, mut deleted) = (after, false);
        let mut messages = Vec::new();
        while at < end {
            let page = self.client.replay(at, PAGE)?;
            deleted |= page.gap.is_some();
            let before = at;
            for value in page.messages {
                let Some(seq) = message::seq_of(&value).filter(|seq| *seq > at) else {
                    continue;
                };
                at = seq;
                if seq <= end {
                    messages.push(value);
                }
            }
            if at == before {
                break;
            }
        }
        Ok((messages, deleted))
    }
}

impl Broker for Live<'_> {
    fn me(&self) -> Result<String, CoorError> {
        let answer = self.client.get_json("identity")?;
        answer["agent"]
            .as_str()
            .filter(|agent| message::is_agent_id(agent))
            .map(str::to_string)
            .ok_or_else(|| CoorError::Protocol("the identity answer has no agent id".into()))
    }

    fn lines(&self) -> Result<Vec<Line>, CoorError> {
        let head = self.client.replay(0, 1)?.last_seq;
        let (messages, _) = self.messages(head.saturating_sub(WINDOW), head)?;
        Ok(messages
            .iter()
            .filter_map(|value| council_line(value, self.settings))
            .collect())
    }

    /// Page by page back from the newest message to the seek. The id of a
    /// council with voters has the minute of its seek: the read stops there.
    fn lines_of(&self, id: &str) -> Result<Vec<Line>, CoorError> {
        let Some(since) = state::seek_after(id) else {
            return self.lines();
        };
        let mut end = self.client.replay(0, 1)?.last_seq;
        let mut lines: Vec<Line> = Vec::new();
        while end > 0 {
            let after = end.saturating_sub(u64::from(PAGE));
            let (messages, deleted) = self.messages(after, end)?;
            let too_old = messages
                .iter()
                .filter_map(time_of)
                .next()
                .is_some_and(|ts| ts < since);
            let mut part: Vec<Line> = messages
                .iter()
                .filter_map(|value| council_line(value, self.settings))
                .collect();
            let found = part.iter().any(|line| state::is_seek_of(id, line));
            part.append(&mut lines);
            lines = part;
            if found || too_old || deleted {
                break;
            }
            end = after;
        }
        Ok(lines)
    }

    fn roster(&self) -> Result<Vec<String>, CoorError> {
        let answer = self.client.get_json("presence")?;
        Ok(view::roster(&answer))
    }

    fn send(&self, to: &str, body: &str) -> Result<(), CoorError> {
        send::run(
            self.settings,
            self.token,
            &SendOptions::new(to, body),
            &mut std::io::sink(),
        )
    }

    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
    }
}

/// The broker time of a message, in seconds.
fn time_of(value: &Value) -> Option<i64> {
    value["ts"].as_str().and_then(pick_issue::parse_time)
}

/// A council line from one replayed message, after the envelope check.
fn council_line(value: &Value, settings: &Settings) -> Option<Line> {
    let envelope = message::parse_envelope(value, &settings.channel).ok()?;
    if value["kind"] != "msg" {
        return None;
    }
    let body = value["body"].as_str()?;
    if !body.starts_with("COUNCIL ") {
        return None;
    }
    Some(Line {
        seq: envelope.seq,
        ts: time_of(value)?,
        from: envelope.from,
        to: envelope.to,
        body: body.to_string(),
    })
}
