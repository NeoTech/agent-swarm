//! `coor monitor --release-on-hold` (NeoTech/agent-swarm#528): while a stopping HOLD or FREEZE is in force (the rules of `agent/holds.rs`), from a typed command or the holder of `coordinator:main`, after the replay, and no session watch record exists (#387), the monitor releases the work leases and the build slots of its agent before the heartbeat renews them; routes of docs/protocol.md (sections 1, 5, 7 and 26).

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{json, Value};

use crate::agent::holds::{self, Effect, Hold, Holds};
use crate::error::CoorError;
use crate::http::Client;
use crate::lease_release::{self, Failure};
use crate::message::{Envelope, Reader};
use crate::settings::Settings;
use crate::status::{self, Action};

/// The reason of each release, in the `lease` message of the broker.
const REASON: &str = "hold";
/// The one coordinator key of a channel: its holder can stop agents with a text HOLD.
const COORDINATOR_KEY: &str = "coordinator:main";

/// The stopping holds that one monitor saw. They are not kept in a file: a
/// monitor that starts again releases nothing until a new HOLD arrives.
#[derive(Debug, Default)]
pub(super) struct HoldRelease {
    /// False without `--release-on-hold`: nothing is read and nothing is sent.
    on: bool,
    holds: Holds,
    /// True while the status `stopped` of a release is the one that this monitor set.
    reported: bool,
    /// True after the note of a session watch record that cannot be read, until a read works.
    record_noted: bool,
    /// The `seq` of each stopping hold that came as a typed command: the
    /// broker accepts a command only from a sender that may send one.
    typed: BTreeSet<u64>,
    /// The `last_seq` of the `subscribed` frame of this connection. A release
    /// waits until the cursor reaches it: the replay can hold the end of a hold.
    live_at: Option<u64>,
    /// The role of the token, from the identity route, after one good answer.
    role: Option<String>,
    /// The last note of a release that did not happen: the same note comes one time.
    refused: Option<String>,
}

/// The time of this host in Unix seconds.
fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

impl HoldRelease {
    /// `--release-on-hold` needs the agent id: the leases of the holder are the ones to release.
    pub(super) fn new(on: bool, settings: &Settings) -> Result<HoldRelease, CoorError> {
        if on && settings.agent_id.is_none() {
            return Err(CoorError::Config(
                "--release-on-hold needs an agent id: the monitor releases the leases of its agent"
                    .into(),
            ));
        }
        Ok(HoldRelease {
            on,
            ..HoldRelease::default()
        })
    }

    /// Apply one message. True when it started or ended a hold. A message
    /// never releases a lease: it can be a replay of an old HOLD whose GO
    /// comes one message later. Only the heartbeat releases.
    pub(super) fn see(&mut self, value: &Value, envelope: &Envelope, reader: &Reader) -> bool {
        self.see_at(value, envelope, reader, now())
    }

    fn see_at(&mut self, value: &Value, envelope: &Envelope, reader: &Reader, now: i64) -> bool {
        if !self.on {
            return false;
        }
        let Some(me) = reader.agent_id.as_deref() else {
            return false;
        };
        // Only a message for this agent counts, also with `--all`.
        let to_me = Reader {
            all: false,
            ..reader.clone()
        };
        if !to_me.wants(envelope) {
            return false;
        }
        let Some(msg) = holds::parse(value, me, now) else {
            return false;
        };
        // The monitor does not know the issue of a `HOLD #N` to all: it does not stop for it.
        let effect = self.holds.apply(me, &msg, &|_| false, now);
        if msg.typed && matches!(effect, Effect::Stop(_)) {
            self.typed.insert(msg.seq);
        }
        let kept: BTreeSet<u64> = self.holds.list.iter().map(|h| h.seq).collect();
        self.typed.retain(|seq| kept.contains(seq));
        matches!(effect, Effect::Stop(_) | Effect::Ended(_))
    }

    /// A new connection: no release until its `subscribed` frame names the last message.
    pub(super) fn connected(&mut self) {
        self.live_at = None;
    }

    /// The `subscribed` frame of the stream. A broker that gives no
    /// `last_seq` gets no release: the monitor cannot see the replay end.
    pub(super) fn subscribed(&mut self, frame: &Value) {
        self.live_at = frame.get("last_seq").and_then(Value::as_u64);
    }

    /// The label of the first stopping hold whose sender the broker checked:
    /// a typed command, or a text from the holder of `coordinator:main`. A
    /// text HOLD of a different sender is data (threat model, section 1).
    fn authorized(&self, coordinator: Option<&str>) -> Option<String> {
        self.holds
            .list
            .iter()
            .filter(|hold| hold.stop)
            .find(|hold| {
                self.typed.contains(&hold.seq) || coordinator == Some(hold.sender.as_str())
            })
            .map(Hold::label)
    }

    /// Add a note of a release that did not happen, unless it is the last one.
    fn refuse(&mut self, notes: &mut Vec<String>, text: String) {
        if self.refused.as_deref() != Some(text.as_str()) {
            notes.push(text.clone());
            self.refused = Some(text);
        }
    }

    /// The role of the token. The answer must name the agent of the monitor.
    fn role(&mut self, client: &Client, agent: &str) -> Result<String, String> {
        if let Some(role) = &self.role {
            return Ok(role.clone());
        }
        let answer = client
            .get_json("identity")
            .map_err(|err| format!("could not read the role of the token: {err}"))?;
        if let Some(owner) = answer["agent"].as_str().filter(|owner| *owner != agent) {
            return Err(format!("the token is the token of {owner}, not of {agent}"));
        }
        let role = answer["role"]
            .as_str()
            .ok_or("the identity answer has no role")?
            .to_string();
        self.role = Some(role.clone());
        Ok(role)
    }

    /// The label of the hold that permits a release now. `session` is true
    /// while a session watch record exists: the held session finishes its
    /// work with its leases.
    fn due(&mut self, session: bool, now: i64) -> Option<String> {
        if !self.on {
            return None;
        }
        self.holds.expire(now);
        if session {
            return None;
        }
        self.holds.stopping().map(Hold::label)
    }

    /// True while a session runs, and the note of a record that cannot be
    /// read. Only a missing record means "no session": with a different
    /// read error the leases stay, and the note comes one time.
    fn session(&mut self, record: &Path) -> (bool, Option<String>) {
        match crate::watch::exists(record) {
            Ok(session) => {
                self.record_noted = false;
                (session, None)
            }
            Err(kind) => {
                let first = !std::mem::replace(&mut self.record_noted, true);
                let note = first.then(|| {
                    format!("could not read the session watch record ({kind}); the leases stay")
                });
                (true, note)
            }
        }
    }

    /// The holds ended: the `stopped` of a release must not stay. This
    /// releases nothing, so it is safe after each message. A failed clear
    /// keeps `reported`, so the next check tries the clear again.
    fn ended(&mut self, client: &Client) -> Option<String> {
        if !self.reported || self.holds.stopping().is_some() {
            return None;
        }
        let result = status::apply(client, &Action::Clear(Some("stopped".into())));
        self.reported = result.is_err();
        result
            .err()
            .map(|err| format!("could not clear the status stopped: {err}"))
    }

    /// One check before a heartbeat of the read loop. Each failure is a
    /// note for the diagnostic output, never an error.
    /// `position` is the cursor of the monitor.
    fn beat(&mut self, client: &Client, settings: &Settings, position: u64) -> Vec<String> {
        let Some(agent) = settings.agent_id.as_deref().filter(|_| self.on) else {
            return Vec::new();
        };
        let record = crate::watch::record_path(&settings.home, &settings.channel, agent);
        let (session, note) = self.session(&record);
        let mut notes: Vec<String> = note.into_iter().collect();
        let Some(first) = self.due(session, now()) else {
            self.refused = None;
            notes.extend(self.ended(client));
            return notes;
        };
        match self.live_at {
            Some(last) if position >= last => {}
            // The replay of this connection is not read yet: a later message can end the hold.
            Some(_) => return notes,
            None => {
                let text =
                    format!("the stream named no last message (last_seq): no release ({first})");
                self.refuse(&mut notes, text);
                return notes;
            }
        }
        // A token that can release the lease of a different agent must not
        // send a forced release: a lease can change its holder after the list.
        let reason = match self.role(client, agent) {
            Ok(role) if role == "admin" => {
                let text = format!("the token has the role admin, which can release the lease of a different agent: no release ({first})");
                self.refuse(&mut notes, text);
                return notes;
            }
            // A coordinator release with no reason is refused for a lease of a different agent.
            Ok(role) if role == "coordinator" => None,
            Ok(_) => Some(REASON),
            Err(text) => {
                self.refuse(&mut notes, format!("{text}: no release ({first})"));
                return notes;
            }
        };
        let leases = match lease_release::listed_retry(client) {
            Ok(leases) => leases,
            Err(err) => {
                notes.push(format!(
                    "could not list the leases to release them ({first}): {err}"
                ));
                return notes;
            }
        };
        let coordinator = leases
            .iter()
            .find(|lease| lease.key == COORDINATOR_KEY)
            .map(|lease| lease.holder.as_str());
        let Some(label) = self.authorized(coordinator) else {
            let text = format!("{first} is not a typed command and its sender does not hold {COORDINATOR_KEY}: no release");
            self.refuse(&mut notes, text);
            return notes;
        };
        self.refused = None;
        let mut released = 0;
        let mine = leases
            .iter()
            .filter(|l| l.holder == agent && lease_release::work_or_build(l));
        for lease in mine {
            // A session can start while the list is read: read the record again before each release.
            let (session, note) = self.session(&record);
            notes.extend(note);
            if session {
                break;
            }
            let key = &lease.key;
            match lease_release::release(client, key, reason) {
                Ok(()) => {
                    released += 1;
                    notes.push(format!("released the lease {key}: {label}, no session"));
                }
                Err(Failure::BadKey) => notes.push(format!(
                    "the lease {key:?} has a key that coor cannot release"
                )),
                Err(Failure::Refused(err)) => {
                    notes.push(format!("could not release the lease {key}: {err}"));
                }
            }
        }
        if released > 0 {
            let text = lease_release::stopped_text(&label, released);
            let text = status::one_line("text", &text).unwrap_or_else(|_| "hold".into());
            match status::apply(
                client,
                &Action::Set(json!({"state": "stopped", "text": text})),
            ) {
                Ok(_) => self.reported = true,
                Err(err) => notes.push(format!("could not set the status stopped ({text}): {err}")),
            }
        }
        notes
    }
}

impl super::Session<'_> {
    /// Issue #528: release the leases of a held agent with no session; a failure is a note.
    pub(super) fn hold_beat(&mut self) {
        let position = self.position();
        for note in self.hold.beat(&self.client, self.settings, position) {
            self.note(&note);
        }
    }

    /// Issue #528: clear the status of a release when its hold ended; this releases nothing.
    pub(super) fn hold_ended(&mut self) {
        if let Some(note) = self.hold.ended(&self.client) {
            self.note(&note);
        }
    }
}

#[cfg(test)]
#[path = "monitor_hold_tests.rs"]
mod tests;
