//! The loop of `coor channel` (NeoTech/agent-swarm#480): read bounded JSON-RPC lines from stdin, answer them, and send each event of the hand-off folder once, with the cursor stored after the write and one reader lock for each folder; MCP stdio transport (one JSON-RPC message per line) from the MCP specification, lock from the Rust standard library (`std::fs::File::try_lock`).

use std::fs::{File, TryLockError};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc::Sender;

use serde_json::Value;

use super::handoff::{self, Record};
use super::mcp::{self, Answer};
use crate::cursor::Lock;

/// The longest input line. A longer line gets an error and is dropped.
pub const MAX_LINE: usize = 1024 * 1024;

/// One input line of the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Line(Vec<u8>),
    /// A line longer than [`MAX_LINE`]. Its bytes are dropped.
    TooLong,
}

/// Read lines from `input` and send them, until the end of the input or a
/// read error. A line longer than [`MAX_LINE`] never fills the memory.
pub fn lines(mut input: impl BufRead, tx: &Sender<Input>) {
    let mut line = Vec::new();
    let mut too_long = false;
    loop {
        let buf = match input.fill_buf() {
            Ok(buf) => buf,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        if buf.is_empty() {
            return;
        }
        let (part, used, full) = match buf.iter().position(|b| *b == b'\n') {
            Some(at) => (&buf[..at], at + 1, true),
            None => (buf, buf.len(), false),
        };
        if !too_long {
            if line.len() + part.len() > MAX_LINE {
                too_long = true;
                line = Vec::new();
            } else {
                line.extend_from_slice(part);
            }
        }
        input.consume(used);
        if full {
            let item = if too_long {
                Input::TooLong
            } else {
                Input::Line(std::mem::take(&mut line))
            };
            too_long = false;
            if tx.send(item).is_err() {
                return;
            }
        }
    }
}

/// The server state.
pub struct Server<W: Write> {
    out: W,
    dir: PathBuf,
    /// True after `notifications/initialized`: events can go.
    started: bool,
    /// The position in the events file.
    position: u64,
    /// The time of the last ready mark (Unix seconds).
    beat: i64,
    /// The reader lock: only the server that holds it reads the events,
    /// writes the cursor and the ready mark. The operating system releases
    /// it when the process ends, also after a crash.
    lock: Option<Lock>,
    /// The open lock file while another server holds the lock.
    waiting: Option<File>,
    /// True after the line that says why this server sends no event.
    said_wait: bool,
    /// True when the hand-off folder is gone: the server ends.
    gone: bool,
    /// One line for each problem, for stderr.
    pub notes: Vec<String>,
}

impl<W: Write> Server<W> {
    pub fn new(out: W, dir: PathBuf) -> Server<W> {
        Server {
            out,
            dir,
            started: false,
            position: 0,
            beat: 0,
            lock: None,
            waiting: None,
            said_wait: false,
            gone: false,
            notes: Vec::new(),
        }
    }

    fn send(&mut self, message: &Value) -> io::Result<()> {
        serde_json::to_writer(&mut self.out, message).map_err(io::Error::other)?;
        self.out.write_all(b"\n")?;
        self.out.flush()
    }

    /// Handle one input line at the time `now` (Unix seconds).
    pub fn input(&mut self, input: Input, now: i64) -> io::Result<()> {
        let line = match input {
            Input::TooLong => {
                let reply = mcp::error(
                    Value::Null,
                    mcp::INVALID_REQUEST,
                    "the request is too large",
                );
                return self.send(&reply);
            }
            Input::Line(line) => line,
        };
        match mcp::answer(&line) {
            Answer::Reply(reply) => self.send(&reply),
            Answer::Initialized => {
                if !self.started && !self.check_gone() {
                    self.started = true;
                    self.take(now);
                }
                Ok(())
            }
            Answer::Nothing => Ok(()),
        }
    }

    /// True when this server holds the reader lock.
    pub fn reader(&self) -> bool {
        self.lock.is_some()
    }

    /// True when the hand-off folder is gone: the server must end.
    pub fn gone(&self) -> bool {
        self.gone
    }

    /// Look for the end of the hand-off folder. The first time, one line
    /// goes to stderr.
    fn check_gone(&mut self) -> bool {
        if !self.gone && handoff::gone(&self.dir) {
            self.gone = true;
            self.notes.push(
                "coor channel: the hand-off folder of coor wrap is gone (the session ended); this server ends".into(),
            );
        }
        self.gone
    }

    /// Try to take the reader lock. A server that waits tries again at each
    /// poll, so it takes over when the holder ends, also after a crash.
    fn take(&mut self, now: i64) -> bool {
        if self.lock.is_some() {
            return true;
        }
        let file = match self.waiting.take() {
            Some(file) => file,
            None => match handoff::open_reader_lock(&self.dir) {
                Ok(file) => file,
                Err(err) => {
                    self.wait_note(format!("cannot open the reader lock: {err}"));
                    return false;
                }
            },
        };
        match file.try_lock() {
            Ok(()) => {
                self.lock = Some(Lock { file });
                // The holder before this one stored its cursor after each
                // event: continue after the last event that it sent.
                self.position = handoff::cursor(&self.dir);
                self.mark(now);
                if self.said_wait {
                    self.notes.push(
                        "coor channel: the other server of this session ended; this server sends the events now".into(),
                    );
                }
                true
            }
            Err(TryLockError::WouldBlock) => {
                self.waiting = Some(file);
                self.wait_note(
                    "a different coor channel server sends the events of this session (for example a second claude with the same --mcp-config); this server sends none while that one runs".into(),
                );
                false
            }
            // No lock means no protection: send nothing, try again later.
            Err(TryLockError::Error(err)) => {
                self.wait_note(format!("cannot lock the reader lock: {err}"));
                false
            }
        }
    }

    fn wait_note(&mut self, why: String) {
        if !self.said_wait {
            self.said_wait = true;
            self.notes.push(format!("coor channel: {why}"));
        }
    }

    fn mark(&mut self, now: i64) {
        self.beat = now;
        if let Err(err) = handoff::mark_ready(&self.dir, now) {
            // A gone folder gives its own line at the next poll.
            if !handoff::gone(&self.dir) {
                self.notes
                    .push(format!("coor channel: cannot write the ready mark: {err}"));
            }
        }
    }

    /// Send the new events at the time `now`. The cursor moves after each
    /// written event: a new server of the same session sends it no more.
    /// The result is the number of events sent.
    pub fn poll(&mut self, now: i64) -> io::Result<usize> {
        if self.check_gone() || !self.started || !self.take(now) {
            return Ok(0);
        }
        if now.saturating_sub(self.beat) >= handoff::BEAT_S {
            self.mark(now);
        }
        let mut sent = 0;
        let mut last_nudge = false;
        for line in handoff::read(&self.dir, self.position)? {
            // coor wrap types the lines now: send nothing more.
            if handoff::closed(&self.dir) {
                break;
            }
            let record = line
                .bytes
                .and_then(|bytes| serde_json::from_slice::<Record>(&bytes).ok());
            match record.as_ref().map(|record| record.event(now)) {
                // Nudges in a row are one nudge: each one says "read the log".
                Some(Some(event)) if !(event.is_nudge() && last_nudge) => {
                    self.send(&mcp::event(&event))?;
                    last_nudge = event.is_nudge();
                    sent += 1;
                }
                Some(_) => {}
                None => self
                    .notes
                    .push("coor channel: a line of the hand-off is not an event; skipped".into()),
            }
            self.position = line.end;
            if let Err(err) = handoff::set_cursor(&self.dir, self.position) {
                if self.check_gone() {
                    break;
                }
                return Err(err);
            }
        }
        Ok(sent)
    }

    /// The end of the server: the reader removes the ready mark, then
    /// releases the lock. A server that only waited changes nothing.
    pub fn end(&mut self) {
        if self.lock.is_some() {
            handoff::unmark_ready(&self.dir);
        }
        self.lock = None;
        self.waiting = None;
    }
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
