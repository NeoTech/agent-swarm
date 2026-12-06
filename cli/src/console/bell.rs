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
            return self.say("No unread person message.".into());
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
