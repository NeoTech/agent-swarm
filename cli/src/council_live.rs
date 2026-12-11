//! The broker of a real `coor council` command (NeoTech/agent-swarm#413): the identity, presence and replay routes and `coor send` (docs/protocol.md, sections 4 and 5).

use serde_json::Value;

use super::{view, Broker, PAGE, WINDOW};
use crate::council_state::Line;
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
        let mut after = head.saturating_sub(WINDOW);
        let mut lines = Vec::new();
        while after < head {
            let page = self.client.replay(after, PAGE)?;
            let before = after;
            for value in &page.messages {
                let Some(seq) = message::seq_of(value).filter(|seq| *seq > after) else {
                    continue;
                };
                after = seq;
                if let Some(line) = council_line(value, self.settings) {
                    lines.push(line);
                }
            }
            if after == before {
                break;
            }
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
        ts: value["ts"].as_str().and_then(pick_issue::parse_time)?,
        from: envelope.from,
        to: envelope.to,
        body: body.to_string(),
    })
}
