//! What `coor wrap` does with one monitor line (NeoTech/agent-swarm#446): a nudge, a direct message or nothing; the envelope fields are from docs/protocol.md.

use serde_json::Value;

use crate::message::{self, Reader};
pub use crate::send::DIRECT_WORD;
use crate::status::{self, Signal};

use super::invisible::is_invisible;

/// The longest text of a direct message that `coor wrap` types, in characters.
pub const MAX_DIRECT_CHARS: usize = 2000;

/// A direct message older than this is not typed: after a long stop of
/// `coor wrap`, an old order must not start a turn. It gets the nudge.
pub const MAX_DIRECT_AGE_S: i64 = 900;

/// True when a direct message of the time `sent` can be typed at the time
/// `now`. Check it on arrival and again before the line is typed: a message
/// can wait for a long time behind a dialog or a turn.
pub fn recent(sent: i64, now: i64) -> bool {
    now.abs_diff(sent) <= MAX_DIRECT_AGE_S.unsigned_abs()
}

/// The fixed line of a nudge. It has no text from a message.
pub fn nudge_text(log: &str) -> String {
    format!("[coor nudge] You have new coor messages. Read the new lines of {log}")
}

/// What one monitor line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Type this line (header and cleaned body) into the input field, if the
    /// message is still [`recent`] then.
    Direct {
        line: String,
        /// The broker time of the message, in seconds of the Unix epoch.
        sent: i64,
    },
    /// Type the fixed nudge line.
    Nudge,
    /// The delivery of a stop order (`HOLD`, `STOP`, `FREEZE` or a typed
    /// `pause`). It is not a task: the preflight gate does not hold it (#541).
    Stop(Box<Action>),
    /// A line that needs no keystroke.
    Nothing,
}

impl Action {
    /// The delivery, and true for a stop order.
    pub fn split(self) -> (Action, bool) {
        match self {
            Action::Stop(order) => (*order, true),
            other => (other, false),
        }
    }
}

/// Who the wrapped agent is and whom it trusts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Receiver {
    pub agent_id: String,
    /// The time now, in seconds of the Unix epoch.
    pub now: i64,
    /// The senders whose direct messages are typed (`direct_from`).
    pub direct_from: Vec<String>,
}

/// Replace each control character with a space, join runs of white space
/// and cut the text at `max` characters. No escape sequence, line end or
/// other key code can stay in the result.
pub fn clean(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut space = true;
    let mut count = 0;
    for c in text.chars() {
        let c = if c.is_control() || c.is_whitespace() || is_invisible(c) {
            ' '
        } else {
            c
        };
        if c == ' ' {
            if !space {
                out.push(' ');
                count += 1;
            }
            space = true;
        } else {
            out.push(c);
            count += 1;
            space = false;
        }
        if count >= max {
            break;
        }
    }
    out.trim_end().to_string()
}

/// The broker fields of a monitor line that a channel event names (#480):
/// `from`, `seq` and `ts` of the envelope, never a field of the body.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Envelope {
    pub from: String,
    pub seq: Option<u64>,
    pub ts: String,
}

/// Read the envelope of one monitor line. A missing field stays empty.
pub fn envelope(line: &str) -> Envelope {
    let value = serde_json::from_str::<Value>(line).unwrap_or_default();
    let text = |key: &str| clean(value[key].as_str().unwrap_or_default(), 200);
    Envelope {
        from: text("from"),
        seq: value["seq"].as_u64(),
        ts: text("ts"),
    }
}

/// The cleaned body of a direct line: the text after its header.
pub fn direct_body(line: &str) -> &str {
    line.split_once("] ").map_or("", |(_, body)| body)
}

/// Decide the action of one monitor line. A line that is not a message
/// object (a diagnostic, an `ack` line) needs no keystroke.
pub fn classify(line: &str, me: &Receiver) -> Action {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return Action::Nothing;
    };
    match delivery(&value, me) {
        Action::Nothing => Action::Nothing,
        action if is_stop(value, me) => Action::Stop(Box::new(action)),
        action => action,
    }
}

/// True for a stop order to this agent, by the rule of `status::signal`. The
/// word [`DIRECT_WORD`] before the text does not count.
fn is_stop(mut value: Value, me: &Receiver) -> bool {
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_string();
    let (from, to, body) = (text("from"), text("to"), text("body"));
    if let Some(rest) = body.strip_prefix(DIRECT_WORD) {
        value["body"] = rest.into();
    }
    let reader = Reader {
        agent_id: Some(me.agent_id.clone()),
        // The monitor gives only the lines of the groups of this agent.
        groups: to
            .strip_prefix("group:")
            .map(str::to_string)
            .into_iter()
            .collect(),
        all: false,
    };
    let envelope = message::Envelope {
        seq: 0,
        from,
        to,
        line: String::new(),
    };
    matches!(
        status::signal(&value, &envelope, &reader),
        Some(Signal::Stop(_))
    )
}

/// How the message goes to the tool.
fn delivery(value: &Value, me: &Receiver) -> Action {
    let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default();
    let (from, to, body) = (text("from"), text("to"), text("body"));
    if from.is_empty() || from == me.agent_id {
        return Action::Nothing;
    }
    let lease = &value["lease"];
    if lease["op"] == "expire" && lease["holder"] == me.agent_id.as_str() {
        return Action::Nudge;
    }
    if to == me.agent_id {
        if let Some(direct) = direct_line(value, from, body, me) {
            return direct;
        }
        return Action::Nudge;
    }
    if to.starts_with("group:") || (to == "all" && body.starts_with("COUNCIL ")) {
        return Action::Nudge;
    }
    Action::Nothing
}

/// The line to type for a direct message of a trusted sender. The header
/// comes from the envelope of the broker, not from the body.
fn direct_line(value: &Value, from: &str, body: &str, me: &Receiver) -> Option<Action> {
    if value["kind"] != "msg" || !me.direct_from.iter().any(|id| id == from) {
        return None;
    }
    let rest = body.strip_prefix(DIRECT_WORD)?;
    let seq = value["seq"].as_u64()?;
    let ts = value["ts"].as_str()?;
    let sent = ts.parse::<jiff::Timestamp>().ok()?.as_second();
    if !recent(sent, me.now) {
        return None;
    }
    let body = clean(rest, MAX_DIRECT_CHARS);
    if body.is_empty() {
        return None;
    }
    let header = clean(
        &format!("coor direct · from {from} · seq {seq} · {ts}"),
        200,
    );
    let line = format!("[{}] {body}", header.replace(['[', ']'], ""));
    Some(Action::Direct { line, sent })
}

#[cfg(test)]
#[path = "classify_tests.rs"]
mod tests;
