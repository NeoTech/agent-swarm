//! The writes of `coor wrap` to the tool (NeoTech/agent-swarm#453, #585): the typed line, as a bracketed paste or as keys, and Enter; under the lock of the writer, Enter checks for a key of the user, and both check for an open paste of the user (the lock order of docs/decisions/446-coor-wrap.md).

use std::io::Write;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::deliver::Deliverer;
use super::input::Kind;
use super::paste;
use super::pty_keys::Keys;

/// The writer to the tool. The key thread and the wrapper loop share it.
pub type Writer = Mutex<Box<dyn Write + Send>>;

/// The longest wait of Enter for the rest of a cut start mark (#587). A
/// terminal writes a mark or a report in one write, so the rest comes at
/// once; after this time the cut counts as an open paste.
pub const MARK_WAIT: Duration = Duration::from_millis(500);
const MARK_TICK: Duration = Duration::from_millis(5);

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How a line can go to the tool now (#585).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// The tool has mode 2004 on and its profile allows a bracketed paste.
    Paste,
    Keys,
    /// A paste of the user is open: nothing can go. The text would go into
    /// that paste, and the end of a paste of coor would close it.
    Hold,
}

/// The result of the Type step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// The line went to the tool. The time is for the Enter step.
    Typed(Instant),
    /// Nothing went to the tool: a paste of the user is open. The caller
    /// must give the line back to the deliverer.
    Held,
    /// The write failed. The deliverer forgets the line: it gets no Enter.
    Failed,
}

/// The Type step of the wrapper loop: write the line that the deliverer
/// gave at `now`. `way` is called under the writer lock.
pub fn type_step(
    writer: &Writer,
    deliverer: &mut Deliverer,
    line: &str,
    way: impl FnOnce() -> Way,
    now: Instant,
    note: &mut dyn FnMut(&str),
) -> Line {
    match type_line(writer, line, way, note) {
        Some(true) => Line::Typed(now),
        Some(false) => {
            deliverer.write_failed();
            Line::Failed
        }
        None => Line::Held,
    }
}

/// Write the line without Enter and log it. The writer is locked first, then
/// `way` reads the state: a wait for the lock cannot make it old. A paste
/// goes with its start and its end in one write under the lock, so no key of
/// the user gets into it.
/// A failed write logs a `coor wrap:` line that says so, and no `typed:`
/// line. `Some(false)`: the write failed. `None`: held, nothing was written.
fn type_line(
    writer: &Writer,
    line: &str,
    way: impl FnOnce() -> Way,
    note: &mut dyn FnMut(&str),
) -> Option<bool> {
    let written = {
        let mut tool = lock(writer);
        let way = way();
        if way == Way::Hold {
            return None;
        }
        let bytes = paste::bytes(line, way == Way::Paste);
        tool.write_all(&bytes).and_then(|()| tool.flush())
    };
    match written {
        Ok(()) => {
            note(&format!("coor wrap: typed: {line}"));
            Some(true)
        }
        Err(err) => {
            note(&format!(
                "coor wrap: the write of the line to the tool failed ({err}): \
                 the line is not typed and gets no Enter"
            ));
            Some(false)
        }
    }
}

/// The result of the Enter step.
#[derive(Debug, PartialEq, Eq)]
pub enum Enter {
    Sent,
    /// A key of the user came after the typed line: no Enter.
    KeyAfterText(Kind),
    /// The write of Enter failed. The text is the log line.
    Failed(String),
}

/// Write Enter, unless a key of the user came after `typed_at` or a paste of
/// the user is open (#585).
///
/// The writer is locked first, then `keys` reads the state of the keys. A key that comes now waits for the writer, and a key
/// that came before shows in `keys`. Thus no key can go to the tool
/// between the check and Enter.
///
/// A cut start mark (`Keys::paste_mark`) is not a key yet: Enter waits for
/// its next bytes, with the writer free, for at most `MARK_WAIT` (#587).
pub fn enter(writer: &Writer, typed_at: Option<Instant>, keys: impl Fn() -> Keys) -> Enter {
    let until = Instant::now() + MARK_WAIT;
    let (mut tool, keys) = loop {
        let tool = lock(writer);
        let keys = keys();
        if !keys.paste_mark || Instant::now() >= until {
            break (tool, keys);
        }
        drop(tool);
        std::thread::sleep(MARK_TICK);
    };
    if keys.paste_open {
        return Enter::KeyAfterText(Kind::Paste);
    }
    if typed_at.is_some_and(|at| keys.last > at) {
        return Enter::KeyAfterText(keys.kind);
    }
    match tool.write_all(b"\r").and_then(|()| tool.flush()) {
        Ok(()) => Enter::Sent,
        Err(err) => Enter::Failed(format!(
            "coor wrap: the write of Enter to the tool failed ({err})"
        )),
    }
}

/// [`enter`] for the line of the deliverer: with no Enter, the deliverer
/// types a preflight level line again (#541).
pub fn submit(
    writer: &Writer,
    deliverer: &mut Deliverer,
    typed_at: Option<Instant>,
    keys: impl Fn() -> Keys,
) -> Enter {
    let result = enter(writer, typed_at, keys);
    if result != Enter::Sent {
        deliverer.not_entered();
    }
    result
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod tests;
