//! The runner host gets its secret (docs/decisions/304-runner-enrolment.md, section 13.2, steps 1, 6 and 7): ask, wait for the unlock message of the pinned creating agent, pick the cipher text up one time and open it; NeoTech/agent-swarm#304.

use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};

use super::broker::{read, Asked, Broker, Picked, Row};
use super::seal::{self, Purpose, Sealed, SecretKey};
use super::serve::is_config;
use super::store::Creator;
use crate::channel::Channel;
use crate::error::CoorError;

/// The event of the broker with the wrapped key (worker/src/runner_desk.ts).
const SECRET_EVENT: &str = "runner_secret";
const PAGE: u32 = 100;

/// The host side of one `coor runner add`.
pub(super) struct HostSide<'a> {
    pub broker: &'a dyn Broker,
    pub channel: &'a Channel,
    pub agent: &'a str,
    pub key: &'a SecretKey,
    pub creator: &'a Creator,
    /// Wait between two looks at the channel.
    pub pause: &'a dyn Fn(),
    /// The operator asked for the end.
    pub stop: &'a dyn Fn() -> bool,
}

/// The clear config of one runner. It stays in memory until the runner starts. `Debug` never shows it.
pub(super) struct Opened {
    pub config: String,
    pub label_events: Vec<String>,
}

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Opened(<redacted>)")
    }
}

#[derive(Deserialize)]
struct Payload {
    jit_config: String,
    label_events: Vec<String>,
}

/// The wrapped key of the unlock message.
#[derive(Debug, PartialEq, Eq)]
struct Unlock {
    ephemeral_key: String,
    wrap_nonce: String,
    wrapped_key: String,
}

/// Why a runner ended before its start, in words for the host operator.
fn explain(row: &Row) -> String {
    let code = row.code.as_deref().unwrap_or_default();
    let help = match code {
        "no_creator" => "the creating agent did not answer in time: coor runner serve must run there",
        "not_picked_up" => "the secret was not picked up in time",
        "not_pinned" | "pin_mismatch" => {
            "the creating agent has no good pin for this host: its operator runs coor runner pin with the fingerprint of coor runner key"
        }
        "wide_permission" | "runner_group" | "fork_policy" | "workflow_trigger" | "repository" => {
            "a check of the repository failed: coor runner serve shows the reason"
        }
        _ => "see coor runner list",
    };
    format!(
        "no runner: {} {code} ({help})",
        row.outcome.as_deref().unwrap_or("ended")
    )
}

impl HostSide<'_> {
    /// Ask the broker for one runner.
    pub(super) fn ask(&self, labels: &[String], ttl: Option<u32>) -> Result<Asked, CoorError> {
        let mut order = json!({"op": "request", "labels": labels});
        if let Some(ttl) = ttl {
            order["ttl_seconds"] = ttl.into();
        }
        read(self.broker.call(order)?)
    }

    pub(super) fn finish(&self, id: &str, good: bool) -> Result<(), CoorError> {
        let outcome = if good { "finished" } else { "failed" };
        self.broker
            .call(json!({"op": "finish", "id": id, "outcome": outcome}))
            .map(|_| ())
    }

    pub(super) fn status(&self, id: &str) -> Result<Row, CoorError> {
        read(self.broker.call(json!({"op": "status", "id": id}))?)
    }

    /// The number of the newest message. Ask for it before the request: the unlock message is later.
    pub(super) fn newest(&self) -> Result<u64, CoorError> {
        Ok(self.broker.replay(0, 1)?.last_seq)
    }

    /// Wait for the unlock message, pick the secret up and open it.
    pub(super) fn receive(
        &self,
        asked: &Asked,
        labels: &[String],
        after: u64,
        limit: Duration,
    ) -> Result<Opened, CoorError> {
        // The name goes into a path, so only the form of the broker is good.
        let name_ok = asked.name.starts_with("coor-")
            && asked.name.len() <= 64
            && asked
                .name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
        if !name_ok || asked.labels != labels {
            return Err(CoorError::Protocol(
                "the broker answered with another runner than the request".into(),
            ));
        }
        if asked.creator != self.creator.agent {
            return Err(CoorError::Config(format!(
                "the creating agent of the channel is not the pinned one ({}): ask the admin, then run coor runner enrol again",
                self.creator.agent
            )));
        }
        let unlock = self.wait(asked, after, limit)?;
        let picked: Picked = read(self.broker.call(json!({"op": "pickup", "id": asked.id}))?)?;
        if picked.name != asked.name
            || picked.labels != labels
            || picked.expires_ms != asked.expires_ms
        {
            return Err(CoorError::Protocol(
                "the stored secret is for another runner than the request".into(),
            ));
        }
        let purpose = Purpose {
            channel: self.channel.key(),
            object: asked.id.clone(),
            recipient: self.agent.into(),
            expires_ms: asked.expires_ms,
            labels: labels.to_vec(),
        };
        let sealed = Sealed {
            ephemeral_key: &unlock.ephemeral_key,
            wrap_nonce: &unlock.wrap_nonce,
            wrapped_key: &unlock.wrapped_key,
            sender_key: &picked.sender_key,
            nonce: &picked.nonce,
            ciphertext: &picked.ciphertext,
        };
        let clear = seal::open(self.key, &self.creator.fingerprint, &purpose, &sealed)?;
        // The parser error can quote the secret, so it is dropped.
        let payload: Payload = serde_json::from_slice(&clear)
            .map_err(|_| CoorError::Protocol("the runner secret has a wrong form".into()))?;
        let events_ok = !payload.label_events.is_empty()
            && payload.label_events.iter().all(|event| {
                !event.is_empty() && event.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            });
        if !events_ok || !is_config(&payload.jit_config) {
            return Err(CoorError::Protocol(
                "the runner secret has a wrong form".into(),
            ));
        }
        Ok(Opened {
            config: payload.jit_config,
            label_events: payload.label_events,
        })
    }

    fn wait(&self, asked: &Asked, mut after: u64, limit: Duration) -> Result<Unlock, CoorError> {
        let end = Instant::now() + limit;
        while Instant::now() < end {
            if (self.stop)() {
                return Err(CoorError::Io("stopped before the runner started".into()));
            }
            match self.look(asked, &mut after) {
                Ok(Some(unlock)) => return Ok(unlock),
                Ok(None) => {}
                // The broker can be away for a moment.
                Err(err) if err.is_transient() => {}
                Err(err) => return Err(err),
            }
            (self.pause)();
        }
        Err(CoorError::Transport("no unlock message in time".into()))
    }

    fn look(&self, asked: &Asked, after: &mut u64) -> Result<Option<Unlock>, CoorError> {
        loop {
            let page = self.broker.replay(*after, PAGE)?;
            for message in &page.messages {
                if let Some(unlock) = self.unlock_of(message, asked) {
                    return Ok(Some(unlock));
                }
                *after = (*after).max(crate::message::seq_of(message).unwrap_or(0));
            }
            if page.messages.is_empty() || *after >= page.last_seq {
                break;
            }
        }
        let row = self.status(&asked.id)?;
        if row.state == "ended" {
            return Err(CoorError::Config(explain(&row)));
        }
        Ok(None)
    }

    /// Read the unlock message for this request. A message of another agent is
    /// not one, also when an admin sent it.
    fn unlock_of(&self, message: &Value, asked: &Asked) -> Option<Unlock> {
        let good = message["kind"] == "event"
            && message["event"] == SECRET_EVENT
            && message["from"] == self.creator.agent.as_str()
            && message["to"] == self.agent;
        let parts: Vec<&str> = message["body"].as_str()?.split(' ').collect();
        match parts.as_slice() {
            ["v1", id, ephemeral, nonce, wrapped] if good && *id == asked.id => Some(Unlock {
                ephemeral_key: (*ephemeral).into(),
                wrap_nonce: (*nonce).into(),
                wrapped_key: (*wrapped).into(),
            }),
            _ => None,
        }
    }
}
