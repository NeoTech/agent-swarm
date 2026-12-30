//! The stop words of `coor agent run` (NeoTech/agent-swarm#330): HOLD, STOP, FREEZE, GO and UNFREEZE from a sender that the broker names (`from` comes from its token), with the scope rules of the fleet listener and the FREEZE role rule of #523; message fields from docs/protocol.md (sections 2 and 26).

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::CoorError;

/// A HOLD ends this many seconds after it was sent, unless it is sent again.
pub const HOLD_TTL: i64 = 4 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Hold,
    Freeze,
}

/// One HOLD or FREEZE that is in force.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    pub kind: Kind,
    pub sender: String,
    /// `all`, `#N`, an agent id, `merges`, or empty.
    pub scope: String,
    pub seq: u64,
    /// Unix seconds: the broker time of the message.
    pub at: i64,
    /// True when it stops new rounds. Other holds only go to the session.
    pub stop: bool,
    /// A HOLD that was a FREEZE with no freeze mark (#523). A `holds.json`
    /// of an older version has no such field.
    #[serde(default)]
    pub unmarked_freeze: bool,
}

impl Hold {
    pub fn label(&self) -> String {
        if self.unmarked_freeze {
            return format!("HOLD from {} (a FREEZE with no freeze mark)", self.sender);
        }
        match (self.kind, self.scope.is_empty()) {
            (Kind::Freeze, _) => format!("FREEZE from {}", self.sender),
            (Kind::Hold, true) => format!("HOLD from {}", self.sender),
            (Kind::Hold, false) => format!("HOLD {} from {}", self.scope, self.sender),
        }
    }
}

/// One message for this agent, as the monitor printed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Msg {
    pub seq: u64,
    pub from: String,
    pub to: String,
    /// The stop word and the scope word (empty when there is none).
    pub word: String,
    pub scope: String,
    pub typed: bool,
    /// The broker checked that the sender can send and end a FREEZE (#523):
    /// it marked the message with `may_freeze`, or the message is a typed
    /// command, which the broker accepts from such a sender only.
    pub may_freeze: bool,
    /// Unix seconds: the broker time, or the receive time.
    pub at: i64,
}

/// Read the fields of a printed message. `None` for a line that is not a
/// message, or a typed command whose arguments name a different agent.
pub fn parse(value: &Value, me: &str, now: i64) -> Option<Msg> {
    let seq = value.get("seq")?.as_u64()?;
    let from = value.get("from")?.as_str()?.to_string();
    let to = value.get("to")?.as_str()?.to_string();
    let at = value
        .get("ts")
        .and_then(Value::as_str)
        .and_then(|ts| ts.parse::<jiff::Timestamp>().ok())
        .map_or(now, |ts| ts.as_second().min(now));
    let (word, scope, typed) = match value.get("kind")?.as_str()? {
        "command" => {
            let args = value["command"]["args"].as_array()?;
            if !args.is_empty() && !args.iter().any(|a| a.as_str() == Some(me)) {
                return None;
            }
            let word = match value["command"]["cmd"].as_str()? {
                "hold" | "stop" | "pause" => "HOLD",
                "freeze" => "FREEZE",
                "go" | "resume" => "GO",
                "unfreeze" => "UNFREEZE",
                _ => "",
            };
            (word.to_string(), "all".to_string(), true)
        }
        "msg" => {
            let mut words = value.get("body")?.as_str()?.split_whitespace();
            let first = words.next().unwrap_or("");
            let word = first
                .trim_end_matches([':', '.', ',', '!', ';'])
                .to_string();
            // `HOLD: main is red` has no scope: the text starts after the colon.
            let next = if first.ends_with(':') {
                None
            } else {
                words.next()
            };
            let scope: String = next
                .unwrap_or("")
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '#' | '.' | '_' | '-'))
                .take(44)
                .collect::<String>()
                .trim_end_matches(['.', ',', ':', ';', '!'])
                .to_string();
            (word, scope, false)
        }
        _ => return None,
    };
    Some(Msg {
        seq,
        from,
        to,
        word,
        scope,
        typed,
        // Only the broker writes `may_freeze`: it refuses the field of a client.
        may_freeze: typed || value.get("may_freeze") == Some(&Value::Bool(true)),
        at,
    })
}

/// What one message does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// A HOLD or FREEZE that stops new rounds (its label).
    Stop(String),
    /// A HOLD that does not stop the agent: the next session obeys it.
    Scoped(String),
    /// A GO or UNFREEZE ended these holds.
    Ended(Vec<String>),
    /// A different direct message: the next session reads it.
    Inbox,
    /// A HOLD to all that names a different agent: a log line (the
    /// reason), and the next session reads it.
    NotApplied(String),
    /// Nothing to do, with the reason for the log (empty: no log line).
    Ignore(String),
}

/// The holds in force. They are kept in `holds.json` of the agent folder, so
/// a restart keeps a FREEZE.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holds {
    pub list: Vec<Hold>,
}

impl Holds {
    /// Apply one message. `own(n)` is true when the agent holds a lease on `#n`.
    pub fn apply(&mut self, me: &str, msg: &Msg, own: &dyn Fn(u64) -> bool, now: i64) -> Effect {
        if msg.from.is_empty() || msg.from == me {
            return Effect::Ignore(String::new());
        }
        let direct = msg.to == me;
        let word = if msg.word == "STOP" {
            "HOLD"
        } else {
            msg.word.as_str()
        };
        let scope = msg.scope.to_ascii_lowercase();
        let me_lower = me.to_ascii_lowercase();
        let me = me_lower.as_str();
        let other_agent = !scope.is_empty()
            && scope != "all"
            && scope != "merges"
            && scope != me
            && !scope.starts_with('#');
        match word {
            "HOLD" | "FREEZE" => {
                // A FREEZE whose sender the broker did not check (an older
                // broker, or a message from before #523) is no FREEZE. It
                // counts as `HOLD all`, which each sender can send: it ends
                // after 4 h and gives the sender no more power.
                let unmarked_freeze = word == "FREEZE" && !msg.may_freeze;
                let kind = if word == "HOLD" || unmarked_freeze {
                    Kind::Hold
                } else {
                    Kind::Freeze
                };
                let scope = if unmarked_freeze {
                    "all".to_string()
                } else {
                    scope
                };
                if kind == Kind::Hold && now - msg.at >= HOLD_TTL {
                    return Effect::Ignore(format!(
                        "HOLD seq {} from {} is older than 4 h: it has ended",
                        msg.seq, msg.from
                    ));
                }
                // A FREEZE to all stops each agent, also with a word after
                // it (`FREEZE now`): the loop cannot tell an agent id from a
                // free word, and to stop is the safe side. A HOLD to all
                // that names a different word is not applied, but visibly:
                // a log line, and the next session reads it.
                if !direct && other_agent && word == "HOLD" {
                    return Effect::NotApplied(format!(
                        "HOLD seq {} from {}: scope '{}' is not this agent; not applied",
                        msg.seq, msg.from, scope
                    ));
                }
                let issue = scope.strip_prefix('#').and_then(|n| n.parse::<u64>().ok());
                // The retry of a kept line (#576) is the same message again:
                // a failed lease lookup must not lower the stop that its first
                // try put in the table (review 7 of PR #580).
                let again = self
                    .list
                    .iter()
                    .any(|h| h.kind == kind && h.sender == msg.from && h.seq == msg.seq && h.stop);
                let stop = again
                    || match kind {
                        Kind::Freeze => true,
                        Kind::Hold => {
                            scope == "all" || scope == me || issue.is_some_and(|n| direct || own(n))
                        }
                    };
                let hold = Hold {
                    kind,
                    sender: msg.from.clone(),
                    scope: if kind == Kind::Freeze {
                        String::new()
                    } else {
                        scope.clone()
                    },
                    seq: msg.seq,
                    at: msg.at,
                    stop,
                    unmarked_freeze,
                };
                let label = hold.label();
                match self.list.iter_mut().find(|h| {
                    h.kind == hold.kind
                        && h.sender == hold.sender
                        && h.scope == hold.scope
                        && h.unmarked_freeze == hold.unmarked_freeze
                }) {
                    Some(old) => *old = hold,
                    None => self.list.push(hold),
                }
                if stop {
                    Effect::Stop(label)
                } else {
                    Effect::Scoped(label)
                }
            }
            "GO" | "UNFREEZE" => {
                // A GO ends the HOLDs of its sender. An UNFREEZE ends the
                // FREEZEs of its sender; with the freeze mark (#523) it ends
                // each FREEZE, also of a different sender.
                let each = word == "UNFREEZE" && msg.may_freeze;
                let (ended, kept): (Vec<Hold>, Vec<Hold>) = std::mem::take(&mut self.list)
                    .into_iter()
                    .partition(|h| {
                        let kind = if word == "GO" {
                            h.kind == Kind::Hold
                        } else {
                            h.kind == Kind::Freeze || h.unmarked_freeze
                        };
                        kind && (each || h.sender == msg.from)
                    });
                self.list = kept;
                if ended.is_empty() {
                    let why = if each {
                        "no FREEZE is in force"
                    } else {
                        "no hold of this sender"
                    };
                    return Effect::Ignore(format!(
                        "{word} seq {} from {}: {why}",
                        msg.seq, msg.from
                    ));
                }
                Effect::Ended(ended.iter().map(Hold::label).collect())
            }
            _ if direct && !msg.typed => Effect::Inbox,
            _ => Effect::Ignore(String::new()),
        }
    }

    /// Remove each HOLD older than [`HOLD_TTL`]; the answer names them. A
    /// FREEZE stays until UNFREEZE.
    pub fn expire(&mut self, now: i64) -> Vec<String> {
        let (old, kept): (Vec<Hold>, Vec<Hold>) = std::mem::take(&mut self.list)
            .into_iter()
            .partition(|h| h.kind == Kind::Hold && now - h.at >= HOLD_TTL);
        self.list = kept;
        old.iter().map(Hold::label).collect()
    }

    /// The first hold that stops new rounds.
    pub fn stopping(&self) -> Option<&Hold> {
        self.list.iter().find(|h| h.stop)
    }

    pub fn read(path: &Path) -> Result<Holds, CoorError> {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).map_err(|err| {
                CoorError::Config(format!(
                    "{} is not valid ({err}); fix or remove it",
                    path.display()
                ))
            }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Holds::default()),
            Err(err) => Err(CoorError::Io(format!(
                "cannot read {}: {err}",
                path.display()
            ))),
        }
    }

    pub fn write(&self, path: &Path) -> Result<(), CoorError> {
        let text = serde_json::to_string_pretty(self)
            .map_err(|err| CoorError::Io(format!("cannot encode the holds: {err}")))?;
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, text)
            .and_then(|()| std::fs::rename(&temp, path))
            .map_err(|err| CoorError::Io(format!("cannot write {}: {err}", path.display())))
    }
}

#[cfg(test)]
#[path = "holds_tests.rs"]
mod tests;
