//! The monitor of `coor wrap` (NeoTech/agent-swarm#446) in a thread: each line goes to the log file first, then its action goes to the wrapper; the cursor rule is the one of `coor monitor` (docs/protocol.md, section 8).

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use crate::client_kind::ClientKind;
use crate::credentials::Token;
use crate::error::CoorError;
use crate::monitor::{self, MonitorOptions};
use crate::settings::Settings;

use super::classify::{self, Action, Envelope, Receiver};

/// What the monitor thread sends to the wrapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Feed {
    Action(Action),
    /// The action with the envelope of its line: only for the channel
    /// delivery of #480, which names the sender, `seq` and `ts`.
    Event(Action, Envelope),
    /// A fixed notice of coor itself (for example `review-only` from preflight, #541).
    Notice(String),
    /// The monitor ended with this reason. It does not start again.
    Ended(String),
}

/// The log file, shared by the two writers of the monitor and the wrapper.
#[derive(Clone)]
pub struct Log(Arc<Mutex<File>>);

impl Log {
    /// Open the log for append. The folder is made when it is missing. The
    /// folder and the file are private to the user (#452, `log_file`).
    pub fn open(path: &Path) -> Result<Log, CoorError> {
        let file = super::log_file::open(path)?;
        Ok(Log(Arc::new(Mutex::new(file))))
    }

    /// Append one line and flush it.
    pub fn line(&self, text: &str) -> std::io::Result<()> {
        let mut file = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        file.write_all(format!("{text}\n").as_bytes())?;
        file.flush()
    }
}

/// The state of the start gate: `None` while the start runs, `Some(true)`
/// when the tool runs, `Some(false)` when the start failed.
type GateState = Arc<(Mutex<Option<bool>>, Condvar)>;

/// The start gate of #546: the message lines of the monitor wait until the
/// tool runs. A start step that fails after the monitor start (the commit of
/// the deny rules, the channel session, the program spawn) drops the opener:
/// then the next message line is an error, so the monitor ends before its
/// cursor moves, and the next start replays the message.
pub struct Opener(GateState);

impl Opener {
    /// The tool runs: the monitor lines go on.
    pub fn open(self) {
        set_gate(&self.0, true);
    }
}

impl Drop for Opener {
    /// A drop before `open` closes the gate: the start failed.
    fn drop(&mut self) {
        set_gate(&self.0, false);
    }
}

/// Set the gate once. The first value stays.
fn set_gate(gate: &GateState, open: bool) {
    let (state, changed) = &**gate;
    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
    if state.is_none() {
        *state = Some(open);
        changed.notify_all();
    }
}

/// Wait until the gate is set. A closed gate is an error, and the line is
/// not logged: the monitor must not move its cursor (#546).
fn wait_gate(gate: &GateState) -> std::io::Result<()> {
    let (state, changed) = &**gate;
    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
    while state.is_none() {
        state = changed.wait(state).unwrap_or_else(PoisonError::into_inner);
    }
    if *state == Some(true) {
        Ok(())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "coor wrap did not start the tool",
        ))
    }
}

/// A writer that puts each full line into the log and sends its action.
struct Sink {
    buf: Vec<u8>,
    log: Log,
    tx: Sender<Feed>,
    /// `None` for the diagnostic lines: they need no action.
    me: Option<Receiver>,
    /// True: send [`Feed::Event`] with the envelope (channel delivery).
    envelope: bool,
    /// The start gate (#546). `None`: the lines do not wait (diagnostic lines).
    gate: Option<GateState>,
}

impl Write for Sink {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if let Some(gate) = &self.gate {
            wait_gate(gate)?;
        }
        self.buf.extend_from_slice(data);
        while let Some(end) = self.buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=end).collect();
            let text = String::from_utf8_lossy(&line[..end]).into_owned();
            // The log line is written before the monitor moves its cursor.
            self.log.line(&text)?;
            let Some(me) = &mut self.me else { continue };
            me.now = jiff::Timestamp::now().as_second();
            let action = classify::classify(&text, me);
            if action != Action::Nothing {
                let feed = if self.envelope {
                    Feed::Event(action, classify::envelope(&text))
                } else {
                    Feed::Action(action)
                };
                self.tx.send(feed).map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::BrokenPipe, "coor wrap ended")
                })?;
            }
        }
        Ok(data.len())
    }

    /// The monitor flushes before each cursor move, so a move with no line
    /// before it (a backlog jump) also waits for the start gate (#546).
    fn flush(&mut self) -> std::io::Result<()> {
        self.gate.as_ref().map_or(Ok(()), wait_gate)
    }
}

/// Start the one monitor of the agent. It ends with the process.
/// `kind` is the client kind that the stream names (#463). `envelope`: send
/// each action with its envelope, for the channel delivery (#480). The
/// message lines wait until the caller opens the returned [`Opener`] (#546).
pub fn start(
    settings: Settings,
    token: Token,
    me: Receiver,
    log: Log,
    kind: ClientKind,
    envelope: bool,
) -> (mpsc::Receiver<Feed>, Opener) {
    let (tx, rx) = mpsc::channel();
    let gate: GateState = Arc::new((Mutex::new(None), Condvar::new()));
    let opener = Opener(Arc::clone(&gate));
    std::thread::spawn(move || {
        let options = MonitorOptions {
            skip_backlog: true,
            client_kind: kind,
            ..MonitorOptions::default()
        };
        let sink = |me, gate| Sink {
            buf: Vec::new(),
            log: log.clone(),
            tx: tx.clone(),
            me,
            envelope,
            gate,
        };
        let (mut out, mut diag) = (sink(Some(me), Some(gate)), sink(None, None));
        let why = match monitor::run(&settings, &token, &options, &mut out, &mut diag) {
            Ok(()) => "the monitor ended".to_string(),
            Err(err) => token.scrub(&err.to_string()),
        };
        let _ = log.line(&format!("coor wrap: the monitor ended: {why}"));
        let _ = tx.send(Feed::Ended(why));
    });
    (rx, opener)
}

#[cfg(test)]
#[path = "feed_tests.rs"]
mod tests;
