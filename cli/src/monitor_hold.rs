//! `coor monitor --release-on-hold` (NeoTech/agent-swarm#528): while a stopping HOLD or FREEZE is in force (the rules of `agent/holds.rs`) and no session watch record exists (#387), the monitor releases the work leases and the build slots of its agent before the heartbeat renews them; routes of docs/protocol.md (sections 7 and 26).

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
    /// True while the status `stopped` of a release is the one that this monitor set.
    reported: bool,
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

    /// Apply one message. True when it started or ended a hold, so that the
    /// caller checks the leases now and not at the next heartbeat.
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
        matches!(effect, Effect::Stop(_) | Effect::Ended(_))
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

    /// One check, before a heartbeat and after a stop word. Each failure is
    /// a note for the diagnostic output, never an error.
    fn beat(&mut self, client: &Client, settings: &Settings) -> Vec<String> {
        let Some(agent) = settings.agent_id.as_deref().filter(|_| self.on) else {
            return Vec::new();
        };
        let record = crate::watch::record_path(&settings.home, &settings.channel, agent);
        let session = crate::watch::load(&record).is_some();
        let mut notes = Vec::new();
        let Some(label) = self.due(session, now()) else {
            // The holds ended: the `stopped` of the release must not stay.
            if self.reported && self.holds.stopping().is_none() {
                self.reported = false;
                if let Err(err) = status::apply(client, &Action::Clear(Some("stopped".into()))) {
                    notes.push(format!("could not clear the status stopped: {err}"));
                }
            }
            return notes;
        };
        let leases = match lease_release::held_retry(client, agent) {
            Ok(leases) => leases,
            Err(err) => {
                notes.push(format!(
                    "could not list the leases to release them ({label}): {err}"
                ));
                return notes;
            }
        };
        let mut released = 0;
        for lease in leases.iter().filter(|l| lease_release::work_or_build(l)) {
            let key = &lease.key;
            match lease_release::release(client, key, Some(REASON)) {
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
        for note in self.hold.beat(&self.client, self.settings) {
            self.note(&note);
        }
    }
}

#[cfg(test)]
#[path = "monitor_hold_tests.rs"]
mod tests;
