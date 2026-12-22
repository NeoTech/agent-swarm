//! `coor monitor --release-on-hold` (NeoTech/agent-swarm#528): while a stopping HOLD or FREEZE from a typed command is in force (the rules of `agent/holds.rs`), after the replay with no deleted messages, and no session watch record exists (#387), the monitor releases the work leases and the build slots of its agent before the heartbeat renews them; routes of docs/protocol.md (sections 1, 5, 7 and 26).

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

/// The stopping holds that one monitor saw. They are not kept in a file: a
/// monitor that starts again releases nothing until a new HOLD arrives.
#[derive(Debug, Default)]
pub(super) struct HoldRelease {
    /// False without `--release-on-hold`: nothing is read and nothing is sent.
    on: bool,
    holds: Holds,
    /// The label and the lease count of the status `stopped` that this monitor set for a release.
    reported: Option<(String, usize)>,
    /// True after the note of a session watch record that cannot be read, until a read works.
    record_noted: bool,
    /// The holds that came as a typed command: the broker accepts a command
    /// only from a sender that may send one. A text stop word does not touch
    /// this list: it neither replaces a typed hold nor makes it last longer.
    typed: Holds,
    /// The `last_seq` of the `subscribed` frame of this connection. A release
    /// waits until the cursor reaches it: the replay can hold the end of a hold.
    live_at: Option<u64>,
    /// The role of the token, from the identity route, after one good answer.
    role: Option<String>,
    /// The last note of a release that did not happen: the same note comes one time.
    refused: Option<String>,
    /// The leases that this monitor released and whose status `stopped` the
    /// broker did not take yet: the next heartbeat sends it again.
    unreported: usize,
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
        // A text GO or UNFREEZE ends a typed hold too: the leases stay, the safe side.
        if msg.typed || matches!(effect, Effect::Ended(_)) {
            self.typed.apply(me, &msg, &|_| false, now);
        }
        matches!(effect, Effect::Stop(_) | Effect::Ended(_))
    }

    /// A new connection: no release until its `subscribed` frame names the last message.
    pub(super) fn connected(&mut self) {
        self.live_at = None;
    }

    /// The `subscribed` frame of the stream. A broker that gives no
    /// `last_seq` gets no release: the monitor cannot see the replay end. A
    /// frame that names deleted messages after the cursor (`gap`, or a
    /// `first_seq` past `after` + 1) drops the holds: see [`Self::deleted`].
    pub(super) fn subscribed(&mut self, frame: &Value) -> Option<String> {
        self.live_at = frame.get("last_seq").and_then(Value::as_u64);
        let after = frame.get("after").and_then(Value::as_u64);
        let first = frame.get("first_seq").and_then(Value::as_u64);
        let past =
            matches!((after, first), (Some(after), Some(first)) if first > after.saturating_add(1));
        if frame.get("gap").is_some_and(Value::is_object) || past {
            return self.deleted();
        }
        None
    }

    /// The broker deleted messages that this monitor did not read: one of
    /// them can be the GO or UNFREEZE of a hold that it saw. Drop each hold,
    /// so no release happens until a new stop word comes. This is the safe
    /// side: the leases stay. The note comes only when a hold was dropped.
    pub(super) fn deleted(&mut self) -> Option<String> {
        if !self.on || self.holds.list.is_empty() {
            return None;
        }
        let labels: Vec<String> = self.holds.list.iter().map(Hold::label).collect();
        self.holds = Holds::default();
        self.typed = Holds::default();
        Some(format!(
            "the broker deleted messages that this monitor did not read, so the end of a hold can be lost: dropped {}; no release until a new stop word",
            labels.join(", ")
        ))
    }

    /// The label of the first stopping hold whose sender the broker checked:
    /// a typed command (the broker refuses a command of a token that may not
    /// send one). A text HOLD is data (threat model, section 1): its `from`
    /// is the agent id of the token, and a token of a different role can
    /// have the same agent id as the coordinator.
    fn authorized(&self) -> Option<String> {
        self.typed.stopping().map(Hold::label)
    }

    /// True while a typed hold keeps the status `stopped` of a release: a
    /// stop word or a GO of a different sender must not change that status.
    pub(super) fn owns_status(&self) -> bool {
        self.reported.is_some() && self.authorized().is_some()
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
        self.typed.expire(now);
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

    /// The holds that permit a release ended: the `stopped` of a release
    /// must not stay. A text hold that permits no release does not keep it.
    /// This releases nothing, so it is safe after each message. A failed
    /// clear keeps `reported`, so the next check tries the clear again.
    fn ended(&mut self, client: &Client) -> Option<String> {
        if self.authorized().is_some() {
            return None;
        }
        // No hold permits a release: a report that did not go out is old.
        self.unreported = 0;
        self.reported.as_ref()?;
        match status::apply(client, &Action::Clear(Some("stopped".into()))) {
            Ok(_) => {
                self.reported = None;
                None
            }
            Err(err) => Some(format!("could not clear the status stopped: {err}")),
        }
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
            // A `stopped` of a typed hold that ended must not stay meanwhile.
            Some(_) => {
                notes.extend(self.ended(client));
                return notes;
            }
            None => {
                let text =
                    format!("the stream named no last message (last_seq): no release ({first})");
                self.refuse(&mut notes, text);
                notes.extend(self.ended(client));
                return notes;
            }
        }
        let Some(label) = self.authorized() else {
            let text = format!("{first} is not a typed command, so the broker did not check its sender: no release");
            self.refuse(&mut notes, text);
            // A `stopped` of an earlier typed hold must not stay for this one.
            notes.extend(self.ended(client));
            return notes;
        };
        // A token that can release the lease of a different agent must not
        // send a forced release: a lease can change its holder after the list.
        let reason = match self.role(client, agent) {
            Ok(role) if role == "admin" => {
                let text = format!("the token has the role admin, which can release the lease of a different agent: no release ({label})");
                self.refuse(&mut notes, text);
                return notes;
            }
            // A coordinator release with no reason is refused for a lease of a different agent.
            Ok(role) if role == "coordinator" => None,
            Ok(_) => Some(REASON),
            Err(text) => {
                self.refuse(&mut notes, format!("{text}: no release ({label})"));
                return notes;
            }
        };
        let leases = match lease_release::listed_retry(client) {
            Ok(leases) => leases,
            Err(err) => {
                notes.push(format!(
                    "could not list the leases to release them ({label}): {err}"
                ));
                // A release of an earlier heartbeat still gets its status.
                notes.extend(self.report(client, &label));
                return notes;
            }
        };
        self.refused = None;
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
            match lease_release::release(client, lease, reason) {
                Ok(()) => {
                    self.unreported += 1;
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
        notes.extend(self.report(client, &label));
        notes
    }

    /// Set the status `stopped` for the released leases that it does not
    /// name yet. A failed status keeps the count: the next heartbeat sends
    /// it again, also when its lease list fails. When the named hold ended
    /// and a different typed hold is in force, the status names that one.
    fn report(&mut self, client: &Client, label: &str) -> Option<String> {
        let count = match &self.reported {
            _ if self.unreported > 0 => self.unreported,
            Some((named, count)) if named != label => *count,
            _ => return None,
        };
        let text = lease_release::stopped_text(label, count);
        let text = status::one_line("text", &text).unwrap_or_else(|_| "hold".into());
        match status::apply(
            client,
            &Action::Set(json!({"state": "stopped", "text": text})),
        ) {
            Ok(_) => {
                self.reported = Some((label.to_string(), count));
                self.unreported = 0;
                None
            }
            Err(err) => Some(format!("could not set the status stopped ({text}): {err}")),
        }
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

    /// Issue #528: messages that the monitor did not read are gone; drop the holds.
    pub(super) fn hold_deleted(&mut self) {
        if let Some(note) = self.hold.deleted() {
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
