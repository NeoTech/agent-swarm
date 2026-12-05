//! Reply threads of the message list (issue #314): the `reply_to` rule of worker/src/web_console_commands.ts and schema/message.schema.json; schema/console-view-cases.json.
use super::model::Model;
use crate::message::seq_of;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// The first message of the thread of each loaded message. An answer points to an older loaded
/// message; each other `reply_to` starts a thread. The messages come in seq order.
fn roots<'a>(messages: impl Iterator<Item = &'a Value>) -> HashMap<u64, u64> {
    let mut roots: HashMap<u64, u64> = HashMap::new();
    for message in messages {
        let Some(seq) = seq_of(message) else {
            continue;
        };
        let root = message["reply_to"]
            .as_u64()
            .filter(|to| *to < seq)
            .and_then(|to| roots.get(&to).copied())
            .unwrap_or(seq);
        roots.insert(seq, root);
    }
    roots
}

impl Model {
    pub(super) fn thread_roots(&self) -> HashMap<u64, u64> {
        roots(self.messages.iter())
    }

    /// The messages of the search and of the open thread. As in the web console, one match shows
    /// the whole thread.
    pub(super) fn in_threads(&self) -> Vec<&Value> {
        let roots = self.thread_roots();
        let root = |message: &Value| seq_of(message).and_then(|seq| roots.get(&seq).copied());
        let found: HashSet<u64> = self
            .messages
            .iter()
            .filter(|message| self.matches(message))
            .filter_map(root)
            .collect();
        self.messages
            .iter()
            .filter(|message| {
                root(message).is_some_and(|root| {
                    found.contains(&root) && self.thread.is_none_or(|open| open == root)
                })
            })
            .collect()
    }

    /// Put each answer under its first message. The thread with the newest message is last, so
    /// that the newest message is the last line. While the cursor is above the newest line, a
    /// thread keeps the place that it had when the cursor left, so that the lines do not move.
    pub(super) fn thread_order<'a>(&self, messages: Vec<&'a Value>) -> Vec<&'a Value> {
        let roots = self.thread_roots();
        let key = |message: &Value| {
            let seq = seq_of(message).unwrap_or(0);
            (roots.get(&seq).copied().unwrap_or(seq), seq)
        };
        let until = self.cursor.message.map_or(u64::MAX, |pin| pin.order);
        // The newest message up to `until`, and the first message. A thread that started later
        // takes its place from its first message, so that a new answer does not move it.
        let mut places: HashMap<u64, (Option<u64>, u64)> = HashMap::new();
        for (root, seq) in messages.iter().map(|message| key(message)) {
            let entry = places.entry(root).or_insert((None, seq));
            if seq <= until {
                entry.0 = entry.0.max(Some(seq));
            }
            entry.1 = entry.1.min(seq);
        }
        let mut ordered = messages;
        ordered.sort_by_cached_key(|message| {
            let (root, seq) = key(message);
            let place = places
                .get(&root)
                .map_or(seq, |(held, first)| held.unwrap_or(*first));
            (place, seq)
        });
        ordered
    }

    /// `t`: show only the thread of the message under the cursor; again shows all.
    pub(super) fn toggle_thread(&mut self) {
        let selected = self.selected_message().and_then(seq_of);
        // With an open detail or a waiting new message, the cursor does not start to follow
        // at the end of a thread.
        let hold = self.expanded || self.new_messages() > 0;
        // An open thread closes also when another filter leaves it no line.
        if self.thread.take().is_none() {
            let Some(seq) = selected else {
                return self.warn("No message selected.".into());
            };
            self.thread = self.thread_roots().get(&seq).copied();
        }
        if let Some(seq) = selected {
            match self.cursor.message.as_mut() {
                Some(pin) if hold => pin.seq = seq,
                _ => self.cursor_to(seq),
            }
            // An open message must not change when a new one arrives (#312).
            if self.expanded {
                self.open_detail();
            }
        }
    }

    /// A thread whose messages are no longer loaded must not leave an empty list.
    pub(super) fn drop_old_thread(&mut self) {
        let Some(open) = self.thread else {
            return;
        };
        if !self.thread_roots().values().any(|root| *root == open) {
            self.thread = None;
            self.say(format!("Thread {open} is no longer loaded."));
        }
    }
}
