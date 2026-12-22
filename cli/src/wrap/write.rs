//! The writes of `coor wrap` to the tool (NeoTech/agent-swarm#453, #585): the typed line, as a bracketed paste or as keys, and Enter; Enter checks for a key of the user under the lock of the writer (the lock order of docs/decisions/446-coor-wrap.md).

use std::io::Write;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use super::deliver::Deliverer;
use super::input::Kind;
use super::paste;

/// The writer to the tool. The key thread and the wrapper loop share it.
pub type Writer = Mutex<Box<dyn Write + Send>>;

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The Type step of the wrapper loop: write the line that the deliverer
/// gave at `now`. The result is the time of the typed line for the Enter
/// step. `None`: the write failed, the deliverer forgets the line, and it
/// gets no Enter. `as_paste`: the tool has mode 2004 on now and its profile
/// allows a bracketed paste (#585). It is called under the writer lock.
pub fn type_step(
    writer: &Writer,
    deliverer: &mut Deliverer,
    line: &str,
    as_paste: impl FnOnce() -> bool,
    now: Instant,
    note: &mut dyn FnMut(&str),
) -> Option<Instant> {
    if type_line(writer, line, as_paste, note) {
        Some(now)
    } else {
        deliverer.write_failed();
        None
    }
}

/// Write the line without Enter and log it. The writer is locked first, then
/// `as_paste` reads the mode: a wait for the lock cannot make it old. A paste
/// goes with its start and its end in one write under the lock, so no key of
/// the user gets into it.
/// A failed write logs a `coor wrap:` line that says so, and no `typed:`
/// line. `false`: the write failed.
fn type_line(
    writer: &Writer,
    line: &str,
    as_paste: impl FnOnce() -> bool,
    note: &mut dyn FnMut(&str),
) -> bool {
    let written = {
        let mut tool = lock(writer);
        let bytes = paste::bytes(line, as_paste());
        tool.write_all(&bytes).and_then(|()| tool.flush())
    };
    match written {
        Ok(()) => {
            note(&format!("coor wrap: typed: {line}"));
            true
        }
        Err(err) => {
            note(&format!(
                "coor wrap: the write of the line to the tool failed ({err}): \
                 the line is not typed and gets no Enter"
            ));
            false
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

/// Write Enter, unless a key of the user came after `typed_at`.
///
/// The writer is locked first, then `last_key` reads the time and the kind
/// of the last key. A key that comes now waits for the writer, and a key
/// that came before shows in `last_key`. Thus no key can go to the tool
/// between the check and Enter.
pub fn enter(
    writer: &Writer,
    typed_at: Option<Instant>,
    last_key: impl FnOnce() -> (Instant, Kind),
) -> Enter {
    let mut tool = lock(writer);
    let (key, kind) = last_key();
    if typed_at.is_some_and(|at| key > at) {
        return Enter::KeyAfterText(kind);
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
    last_key: impl FnOnce() -> (Instant, Kind),
) -> Enter {
    let result = enter(writer, typed_at, last_key);
    if result != Enter::Sent {
        deliverer.not_entered();
    }
    result
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod tests;
