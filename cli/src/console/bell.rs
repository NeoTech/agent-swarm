//! The person bell of the console (issue #314): the rule of worker/src/web_console_inbox.ts (#131, #228, #232); schema/console-view-cases.json.
use super::{
    cursor::Focus,
    model::{Mode, Model},
};
use crate::message::seq_of;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The most marks that the console keeps, as the web console.
const KEEP: usize = 2000;

/// The saved marks of each channel and console identity.
pub(super) type Marks = BTreeMap<String, Vec<u64>>;

/// The person messages that the list has shown. The draw knows what is on the screen, so it
/// writes here. No broker acknowledgement goes out.
#[derive(Default)]
pub(super) struct Bell {
    seen: RefCell<BTreeSet<u64>>,
    /// The agents that the last snapshot showed as stalled (#387); `None` before the first snapshot.
    stalled: Option<BTreeSet<String>>,
    /// The agents that became stalled and that the user has not gone to yet.
    alerts: BTreeSet<String>,
    /// True when `stalled_bell = false` is in console.toml.
    stalled_off: bool,
}

/// Only marks that a client cannot forge count (#232). `human` alone does not.
fn person(message: &Value) -> bool {
    let from = message["from"].as_str().unwrap_or("");
    message["kind"] == "msg"
        && (message["notify"] == true
            || message["operator"].is_object()
            || from
                .strip_prefix("web-console")
                .is_some_and(|rest| rest.starts_with([':', '.', '-'])))
}

impl Model {
    /// A stored message can still have the legacy colon sender of the same console user (#130).
    fn is_me(&self, id: &str) -> bool {
        !self.me.is_empty()
            && (id == self.me
                || self
                    .me
                    .strip_prefix("web-console-")
                    .is_some_and(|user| id.strip_prefix("web-console:") == Some(user)))
    }

    /// A person message of another sender to `all` or to this console.
    fn rings(&self, message: &Value) -> bool {
        let id = |key: &str| message[key].as_str().unwrap_or("");
        person(message)
            && !self.is_me(id("from"))
            && (message["to"] == "all" || self.is_me(id("to")))
    }

    /// The sequence numbers of the unread person messages, the oldest first.
    pub(super) fn unread_persons(&self) -> Vec<u64> {
        let seen = self.bell.seen.borrow();
        self.messages
            .iter()
            .filter(|message| self.rings(message))
            .filter_map(seq_of)
            .filter(|seq| !seen.contains(seq))
            .collect()
    }

    /// Issue #387: an agent that changes to `stalled` rings once. The first snapshot only sets the
    /// start state, and an agent that stays stalled does not ring again. An older broker sends no
    /// `stalled`, so nothing rings. A recovered agent loses its alert.
    pub(super) fn note_stalled(&mut self) {
        let now: BTreeSet<String> = self.data["agents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|agent| agent["status"]["stalled"] == true)
            .filter_map(|agent| agent["agent_id"].as_str().map(str::to_owned))
            .collect();
        if let Some(before) = &self.bell.stalled {
            if !self.bell.stalled_off {
                self.bell.alerts.extend(now.difference(before).cloned());
            }
        }
        self.bell.alerts.retain(|id| now.contains(id));
        self.bell.stalled = Some(now);
    }

    /// The agents that became stalled and wait for the user.
    pub(super) fn stall_alerts(&self) -> usize {
        self.bell.alerts.len()
    }

    pub(super) fn set_stalled_bell(&mut self, on: bool) {
        self.bell.stalled_off = !on;
        if !on {
            self.bell.alerts.clear();
        }
    }

    pub(super) fn stalled_bell(&self) -> bool {
        !self.bell.stalled_off
    }

    /// True while the console still reads older pages: the broker has newer messages.
    fn catching_up(&self) -> bool {
        let loaded = self.messages.back().and_then(seq_of).unwrap_or(0);
        self.data["last_seq"]
            .as_u64()
            .is_some_and(|last| last > loaded)
    }

    /// The draw shows `message`. A box over the list hides it, so then it stays unread. The end
    /// of an older page is on the screen only for a moment, so it stays unread too.
    pub(super) fn saw(&self, message: &Value) {
        let covered = self.catching_up()
            || self.help
            || self.copy_text.is_some()
            || matches!(
                self.mode,
                Mode::Target | Mode::Compose | Mode::Confirm | Mode::Sending | Mode::Sent(_)
            );
        if !covered && self.rings(message) {
            if let Some(seq) = seq_of(message) {
                self.bell.seen.borrow_mut().insert(seq);
            }
        }
    }

    /// `n`: the cursor goes to the oldest unread person message. A view filter that hides it
    /// goes away.
    pub(super) fn next_unread(&mut self) {
        let Some(seq) = self.unread_persons().first().copied() else {
            return self.next_stalled();
        };
        self.show_view(0);
        self.cursor.focus = Focus::View;
        self.expanded = false;
        self.raw = false;
        let shown = |model: &Self| model.visible().iter().any(|m| seq_of(m) == Some(seq));
        if !shown(self) {
            self.search.clear();
            self.thread = None;
            self.kind = 0;
            self.keep_selected(|model| {
                model.filter_agent = false;
                model.role = 0;
            });
            self.say(format!("Filters cleared to show message {seq}."));
        }
        self.cursor_to(seq);
    }

    /// `n` with no unread person message: the fleet cursor goes to the first stalled alert (the smallest agent id).
    fn next_stalled(&mut self) {
        let Some(id) = self.bell.alerts.iter().next().cloned() else {
            return self.say("No unread person message.".into());
        };
        self.bell.alerts.remove(&id);
        self.cursor.focus = Focus::Fleet;
        let at = |model: &Self| {
            model
                .agents()
                .iter()
                .position(|agent| agent["agent_id"].as_str() == Some(&id))
        };
        let mut found = at(self);
        let mut cleared = false;
        if found.is_none() {
            // A filter hides the agent: clear the fleet filters, as `next_unread` does for a message.
            self.fleet_filter.clear();
            self.role = 0;
            self.doing.filter = 0;
            self.outdated = false;
            found = at(self);
            if found.is_none()
                && self.data["agents"].as_array().is_some_and(|all| {
                    all.iter()
                        .any(|agent| agent["agent_id"].as_str() == Some(&id))
                })
            {
                // The services, retired or gone rule hides it: show all three.
                self.show_services = true;
                self.show_retired = true;
                self.show_gone = true;
                found = at(self);
            }
            cleared = found.is_some();
        }
        match found {
            Some(at) => {
                self.selected = at;
                let note = if cleared { "; filters cleared" } else { "" };
                self.say(format!("{id} is stalled{note}."));
            }
            None => self.say(format!("{id} is stalled; it is not in the fleet.")),
        }
    }

    fn marks_key(&self) -> Option<String> {
        (!self.me.is_empty()).then(|| format!("{} {}", self.channel, self.me))
    }

    pub(super) fn restore_marks(&mut self, marks: &Marks) {
        if let Some(saved) = self.marks_key().and_then(|key| marks.get(&key)) {
            self.bell.seen.borrow_mut().extend(saved);
        }
    }

    /// The `[seen]` table of console.toml. The marks of each other channel and identity stay.
    pub(super) fn marks_toml(&self, home: &Path) -> String {
        #[derive(Default, serde::Deserialize)]
        #[serde(default)]
        struct Saved {
            seen: Marks,
        }
        // A file that cannot be read has no mark to keep.
        let mut marks = std::fs::read_to_string(home.join("console.toml"))
            .ok()
            .and_then(|text| toml::from_str::<Saved>(&text).ok())
            .unwrap_or_default()
            .seen;
        if let Some(key) = self.marks_key() {
            let seen = self.bell.seen.borrow();
            let old = seen.len().saturating_sub(KEEP);
            marks.insert(key, seen.iter().skip(old).copied().collect());
        }
        let mut text = String::from("[seen]\n");
        for (key, seqs) in marks {
            // A JSON string and a JSON number list are also TOML.
            text.push_str(&format!("{} = {}\n", Value::from(key), Value::from(seqs)));
        }
        text
    }
}
