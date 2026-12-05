//! Pane focus and the cursor of each pane (NeoTech/agent-swarm#309); Crossterm key codes and docs/console.md.
use super::{audit, model::Model};
use crate::message;
use crossterm::event::KeyCode;
use std::cell::Cell;

/// The pane that Up, Down, the page keys, Home, End and Enter act on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Focus {
    /// The pane of the selected view: messages, leases, traffic, connections or audit.
    #[default]
    View,
    Fleet,
}

/// A message cursor above the newest message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Pin {
    /// The sequence number of the message under the cursor.
    pub seq: u64,
    /// The newest sequence number that the reader has seen; later messages are new.
    seen: u64,
    /// The newest sequence number when the cursor left it: the threads keep their places of
    /// that time (#314).
    pub order: u64,
}

#[derive(Default)]
pub(super) struct Cursor {
    pub focus: Focus,
    /// `None`: the cursor follows the newest message.
    pub message: Option<Pin>,
    /// The line cursor of the other views: index and item key. `None`: the first line.
    pub line: Option<(usize, String)>,
    /// The draw knows the sizes, so it writes these for the keys and for the next draw.
    pub top_seq: Cell<u64>,
    pub top_line: Cell<usize>,
    pub fleet_page: Cell<usize>,
    pub view_page: Cell<usize>,
}

impl Cursor {
    /// A new view or filter starts at its first line. The message cursor stays on its message.
    pub fn reset_line(&mut self) {
        self.line = None;
        self.top_line.set(0);
    }
}

/// The index of the line of `wanted`. A message that a filter hides or that is no longer loaded
/// gives the next newer one. The threads put the lines out of seq order.
pub(super) fn anchor(seqs: &[u64], wanted: u64) -> Option<usize> {
    seqs.iter()
        .enumerate()
        .filter(|(_, seq)| **seq >= wanted)
        .min_by_key(|(_, seq)| **seq)
        .map(|(at, _)| at)
}

/// The newest message that the reader has reached with the cursor on `seqs[at]`. A new message
/// below the cursor is not reached, also when the cursor line is newer: the threads put the
/// lines out of seq order.
fn reached(seqs: &[u64], at: usize, seen: u64) -> u64 {
    let (above, below) = seqs.split_at(seqs.len().min(at + 1));
    let waiting = below.iter().filter(|seq| **seq > seen).min();
    above
        .iter()
        .filter(|seq| waiting.is_none_or(|first| *seq < first))
        .fold(seen, |newest, seq| newest.max(*seq))
}

/// The new index in a list of `len` lines. Home is the oldest line and End the newest.
fn step(at: usize, len: usize, key: KeyCode, page: usize, newest_first: bool) -> usize {
    let last = len.saturating_sub(1);
    let page = page.max(1);
    match key {
        KeyCode::Up | KeyCode::Char('k') => at.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => at.saturating_add(1).min(last),
        KeyCode::PageUp => at.saturating_sub(page),
        KeyCode::PageDown => at.saturating_add(page).min(last),
        KeyCode::Home if newest_first => last,
        KeyCode::Home => 0,
        KeyCode::End if newest_first => 0,
        KeyCode::End => last,
        _ => at,
    }
}

impl Model {
    /// The sequence numbers of the visible messages, in the order of the lines.
    fn visible_seqs(&self) -> Vec<u64> {
        self.visible()
            .into_iter()
            .filter_map(message::seq_of)
            .collect()
    }
    /// The index of the message cursor.
    pub(super) fn message_at(&self, seqs: &[u64]) -> usize {
        let last = seqs.len().saturating_sub(1);
        self.cursor
            .message
            .map_or(last, |pin| anchor(seqs, pin.seq).unwrap_or(last))
    }
    /// The count of messages that arrived after the cursor left the newest one.
    pub(super) fn new_messages(&self) -> usize {
        self.cursor.message.map_or(0, |pin| {
            self.visible_seqs()
                .iter()
                .filter(|seq| **seq > pin.seen)
                .count()
        })
    }
    /// Put the message cursor on `seqs[at]`. The last line with the newest message means: follow.
    /// While the threads hold their places, the last line can be an older message.
    fn put_message(&mut self, seqs: &[u64], at: usize) {
        let newest = self.messages.back().and_then(message::seq_of);
        let follows = |seq: &u64| at + 1 == seqs.len() && seqs.iter().all(|other| other <= seq);
        self.cursor.message = match (seqs.get(at), newest) {
            (Some(&seq), Some(newest)) if !follows(&seq) => Some(Pin {
                seq,
                seen: self
                    .cursor
                    .message
                    .map_or(newest, |pin| reached(seqs, at, pin.seen)),
                order: self.cursor.message.map_or(newest, |pin| pin.order),
            }),
            _ => None,
        };
    }
    /// Put the message cursor on the message `seq`.
    pub(super) fn cursor_to(&mut self, seq: u64) {
        let seqs = self.visible_seqs();
        if let Some(at) = anchor(&seqs, seq) {
            self.put_message(&seqs, at);
        }
    }
    /// A key of the focused pane: Up, Down, `k`, `j`, PgUp, PgDn, Home or End.
    pub(super) fn move_cursor(&mut self, key: KeyCode) {
        if self.cursor.focus == Focus::Fleet {
            let len = self.agents().len();
            let page = self.cursor.fleet_page.get();
            self.selected = step(self.selected, len, key, page, false);
            return;
        }
        let page = self.cursor.view_page.get();
        if self.panel == 0 {
            // End follows, also when the newest message is not on the last held line.
            if key == KeyCode::End {
                self.cursor.message = None;
                return;
            }
            let seqs = self.visible_seqs();
            if !seqs.is_empty() {
                let at = step(self.message_at(&seqs), seqs.len(), key, page, false);
                self.put_message(&seqs, at);
            }
            return;
        }
        let rows = self.pane_rows();
        if rows.items.is_empty() {
            return;
        }
        // Connections and Audit show the newest line first.
        let newest_first = matches!(self.panel, 3 | audit::PANEL);
        let at = step(
            rows.at(self.cursor.line.as_ref()),
            rows.items.len(),
            key,
            page,
            newest_first,
        );
        self.cursor.line = (at > 0).then(|| (at, rows.items[at].key.clone()));
    }
    /// Enter opens the message under the cursor. A new message must not replace the open one.
    pub(super) fn open_detail(&mut self) {
        let seqs = self.visible_seqs();
        let at = self.message_at(&seqs);
        if let (Some(&seq), Some(newest)) = (seqs.get(at), self.messages.back()) {
            let newest = message::seq_of(newest).unwrap_or(seq);
            let old = self.cursor.message;
            self.cursor.message = Some(Pin {
                seq,
                seen: old.map_or(newest, |pin| pin.seen),
                order: old.map_or(newest, |pin| pin.order),
            });
        }
        self.expanded = true;
    }
    /// Close the message detail. A cursor on the newest message follows again.
    pub(super) fn close_detail(&mut self) {
        if self.expanded && self.panel == 0 {
            let seqs = self.visible_seqs();
            let at = self.message_at(&seqs);
            self.put_message(&seqs, at);
        }
        self.expanded = false;
        self.raw = false;
    }
}
