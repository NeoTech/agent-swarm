//! The key thread of `coor wrap` (NeoTech/agent-swarm#446, #459, #585): the bytes of the user go to the tool unchanged, and the wrapper loop sees the last key and an open paste of the user; the paste marks are from the public xterm "Control Sequences" document (mode 2004).

use std::io::{Read, Write};
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use std::time::Instant;

use super::input::{Input, Kind, TraceGate};
use super::pty::Shared;
use super::write::{lock, Writer};

/// The log line of a hold: one line for each open paste that holds a line.
pub(super) const PASTE_OPEN: &str = "coor wrap: a paste of the user has started and its end \
did not come yet: coor sends nothing to the tool until the paste ends. The messages wait";

/// What the wrapper loop knows about the keys of the user.
#[derive(Debug, Clone, Copy)]
pub struct Keys {
    /// The time of the last key.
    pub last: Instant,
    /// The kind of the last key, for the log. Never the text.
    pub kind: Kind,
    /// The tool has the start of a paste of the user, or gets it next, and
    /// does not have its end (#585). Only the end from the user clears it.
    pub paste_open: bool,
    /// `paste_open` comes only from a start mark that a read cut: it is not
    /// known yet if a paste or a report comes (#587). Enter waits.
    pub paste_mark: bool,
}

/// Pass the keys of the user to the tool until the input or the tool ends. A
/// report or an answer of the terminal (focus, mouse, cursor position, ...)
/// also goes to the tool, but it is not a key (#459). `trace` gets a line for
/// each kind of sequence.
///
/// A paste counts as open before its start goes to the tool, and until its
/// end is written. The loop reads `paste_open` under the writer lock, so it
/// never writes into a paste that the tool still reads.
pub(super) fn pass_on(
    mut input: impl Read,
    shared: &Mutex<Shared>,
    writer: &Writer,
    trace: Option<&Sender<String>>,
) {
    let mut buf = [0u8; 1024];
    let (mut classifier, mut gate) = (Input::default(), TraceGate::default());
    while let Ok(n) = input.read(&mut buf) {
        if n == 0 {
            break;
        }
        let seen = classifier.feed(&buf[..n]);
        let (open, mark) = (classifier.paste_open(), classifier.paste_mark());
        let now = {
            // The time is read under the lock: a key that the view of the
            // loop did not have is later than the line of that view.
            let mut shared = lock(shared);
            let now = Instant::now();
            if let Some(kind) = seen.key {
                shared.keys.last = now;
                shared.keys.kind = kind;
            }
            shared.keys.paste_open |= open;
            // A cut mark stays until these bytes are written (#587).
            shared.keys.paste_mark |= mark;
            now
        };
        if let Some(trace) = trace {
            for sequence in &seen.sequences {
                if gate.admit(sequence.kind, now) {
                    let (kind, shape) = (sequence.kind.name(), &sequence.shape);
                    let _ = trace.send(format!("coor wrap: input: {kind} ({shape})"));
                }
            }
        }
        let mut tool = lock(writer);
        if tool.write_all(&buf[..n]).is_err() || tool.flush().is_err() {
            break;
        }
        // Still under the writer lock (the lock order is writer, then shared).
        let mut shared = lock(shared);
        (shared.keys.paste_open, shared.keys.paste_mark) = (open, mark);
    }
}

#[cfg(test)]
#[path = "pty_keys_tests.rs"]
mod tests;
