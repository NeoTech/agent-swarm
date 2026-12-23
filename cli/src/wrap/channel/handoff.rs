//! The hand-off between `coor wrap` and `coor channel` (NeoTech/agent-swarm#480): a private folder with a JSON-lines file of events that `coor wrap` appends, and a byte cursor and a ready mark that the server writes by an atomic rename; JSON Lines (jsonlines.org) and rename() of POSIX.1-2017.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::wrap::classify::{self, MAX_DIRECT_CHARS};
use crate::wrap::log_file;

/// The file of events. Only `coor wrap` appends to it.
pub const EVENTS: &str = "events.jsonl";
/// The byte position after the last event that the server handled.
pub const CURSOR: &str = "cursor";
/// The ready mark: the server writes the time now (Unix seconds) to it
/// after `notifications/initialized` and then each [`BEAT_S`] seconds.
pub const READY: &str = "ready";
/// The closed mark: `coor wrap` uses typed input now; the server sends no
/// more event.
pub const CLOSED: &str = "closed";
/// The lock file of the single reader: the one server that holds its lock
/// sends the events; each other server of the folder sends none.
pub const READER: &str = "reader.lock";
/// The MCP config that `coor wrap` gives to Claude Code.
pub const MCP_CONFIG: &str = "mcp.json";
/// The longest line of the events file. A longer line is skipped.
pub const MAX_RECORD: usize = 64 * 1024;
/// The most bytes that one read of the events file takes.
const MAX_READ: u64 = 1024 * 1024;
/// The time between two writes of the ready mark.
pub const BEAT_S: i64 = 2;
/// A ready mark older than this is the mark of a server that stopped.
pub const STALE_S: i64 = 10;

/// The hand-off folder of one `coor wrap` session.
pub fn folder(home: &Path, session: &str) -> PathBuf {
    home.join("wrap").join(format!("channel-{session}"))
}

/// The number of random bytes in a session id.
const SESSION_RANDOM: usize = 8;

/// A new session id: the process id of `coor wrap`, `-` and 16 random
/// lowercase hexadecimal digits. The system can give the same process id
/// to a later `coor wrap`. Without the random part, a server of the earlier
/// session that still runs would find the folder of the new session by its
/// path and send or mark in it (#513).
pub fn new_session() -> io::Result<String> {
    let mut random = [0u8; SESSION_RANDOM];
    getrandom::fill(&mut random)
        .map_err(|err| io::Error::other(format!("no random source for the session: {err}")))?;
    let hex: String = random.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{}-{hex}", std::process::id()))
}

/// A session id is 1 to 20 ASCII digits (the process id of `coor wrap`),
/// then `-` and 16 lowercase hexadecimal digits. The digits alone are the
/// form of a `coor wrap` before #513: a new `coor channel` still takes it.
pub fn session_ok(session: &str) -> bool {
    let digits =
        |part: &str| (1..=20).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
    match session.split_once('-') {
        None => digits(session),
        Some((pid, random)) => {
            digits(pid)
                && random.len() == 2 * SESSION_RANDOM
                && random
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        }
    }
}

/// The `kind` of an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A direct message of a sender in `direct_from`: its cleaned body.
    Direct,
    /// The fixed nudge text: new lines are in the log. No message text.
    Nudge,
    /// A fixed line of coor itself: the monitor ended.
    Notice,
    /// A fixed line of coor itself: the preflight level changed (#541).
    Preflight,
}

impl Kind {
    /// The `kind` value of the `meta` of the event.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Direct => "direct",
            Kind::Nudge => "nudge",
            Kind::Notice => "notice",
            Kind::Preflight => "preflight",
        }
    }
}

/// One line of the events file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub kind: Kind,
    pub content: String,
    /// `from`, `seq` and `ts` of the broker envelope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ts: Option<String>,
    /// The broker time of a direct message (Unix seconds): the server checks
    /// the 15-minute rule again before it sends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<i64>,
    /// The content of a direct message that became too old: the nudge text,
    /// or none when the nudges are off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late: Option<String>,
}

/// One channel event: `content` and the `meta` pairs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub content: String,
    /// Keys of letters, digits and `_` only (the channels reference).
    pub meta: Vec<(&'static str, String)>,
}

impl Event {
    /// True for an event of kind `nudge`.
    pub fn is_nudge(&self) -> bool {
        self.meta.first().is_some_and(|(_, kind)| kind == "nudge")
    }
}

impl Record {
    /// The event to send at the time `now` (Unix seconds). `None`: nothing
    /// to send (a direct message that became too old while the nudges are
    /// off, or an empty text). Each value is cleaned again here: the server
    /// does not trust the file more than the monitor line.
    pub fn event(&self, now: i64) -> Option<Event> {
        let fresh = self.sent.is_some_and(|sent| classify::recent(sent, now));
        let (kind, content) = match self.kind {
            Kind::Direct if !fresh => (Kind::Nudge, self.late.as_deref()?),
            kind => (kind, self.content.as_str()),
        };
        let content = classify::clean(content, MAX_DIRECT_CHARS);
        if content.is_empty() {
            return None;
        }
        let mut meta = vec![("kind", kind.word().to_string())];
        let text = |value: &Option<String>| {
            value
                .as_deref()
                .map(|v| classify::clean(v, 200))
                .filter(|v| !v.is_empty())
        };
        if let Some(from) = text(&self.from_agent) {
            meta.push(("from_agent", from));
        }
        if let Some(seq) = self.seq {
            meta.push(("seq", seq.to_string()));
        }
        if let Some(ts) = text(&self.ts) {
            meta.push(("ts", ts));
        }
        Some(Event { content, meta })
    }
}

/// The writer of `coor wrap`: it makes the folder and appends the events.
#[derive(Debug)]
pub struct Writer {
    dir: PathBuf,
    file: File,
    end: u64,
}

impl Writer {
    /// Make a new, empty hand-off folder (mode 0700, files 0600 on Unix). A
    /// folder of an earlier session with the same id is removed first.
    pub fn create(dir: &Path) -> io::Result<Writer> {
        match std::fs::symlink_metadata(dir) {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(dir)?,
            Ok(_) => std::fs::remove_file(dir)?,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        let file = log_file::open_private(&dir.join(EVENTS))?;
        Ok(Writer {
            dir: dir.to_path_buf(),
            file,
            end: 0,
        })
    }

    /// The hand-off folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Append one event. The result is the byte position after it: the
    /// server handled it when its cursor is at this position or after it.
    pub fn append(&mut self, record: &Record) -> io::Result<u64> {
        let mut line = serde_json::to_vec(record).map_err(io::Error::other)?;
        line.push(b'\n');
        self.file.write_all(&line)?;
        self.file.flush()?;
        self.end += line.len() as u64;
        Ok(self.end)
    }

    /// Write a private file of the folder (the MCP config). A file that is
    /// there gets the new text. No `set_len` on the append handle: on
    /// Windows an append-only handle has no FILE_WRITE_DATA right, and the
    /// truncation fails with "Access is denied".
    pub fn write_file(&self, name: &str, text: &str) -> io::Result<PathBuf> {
        replace(&self.dir, name, text)?;
        Ok(self.dir.join(name))
    }
}

/// Replace a small private file by a write to a temporary file and a rename:
/// a reader sees the old text or the new text, never a part. A missing
/// folder is an error: the server never makes the folder again.
fn replace(dir: &Path, name: &str, text: &str) -> io::Result<()> {
    let tmp = dir.join(format!("{name}.tmp"));
    let _ = std::fs::remove_file(&tmp);
    let mut file = log_file::open_private_file(&tmp, false)?;
    file.write_all(text.as_bytes())?;
    file.flush()?;
    drop(file);
    std::fs::rename(&tmp, dir.join(name))
}

/// A small file of the folder as a number. Missing or bad: `None`.
fn number<T: std::str::FromStr>(dir: &Path, name: &str) -> Option<T> {
    let mut text = String::new();
    File::open(dir.join(name))
        .and_then(|file| file.take(64).read_to_string(&mut text))
        .ok()?;
    text.trim().parse().ok()
}

/// The cursor of the server. 0 when it has none.
pub fn cursor(dir: &Path) -> u64 {
    number(dir, CURSOR).unwrap_or(0)
}

/// Store the cursor of the server.
pub fn set_cursor(dir: &Path, position: u64) -> io::Result<()> {
    replace(dir, CURSOR, &position.to_string())
}

/// Write the ready mark with the time `now` (Unix seconds).
pub fn mark_ready(dir: &Path, now: i64) -> io::Result<()> {
    replace(dir, READY, &now.to_string())
}

/// True when the ready mark is at most [`STALE_S`] seconds old at `now`.
pub fn ready(dir: &Path, now: i64) -> bool {
    number::<i64>(dir, READY).is_some_and(|at| now.abs_diff(at) <= STALE_S.unsigned_abs())
}

/// Remove the ready mark (the server ends).
pub fn unmark_ready(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(READY));
}

/// Write the closed mark.
pub fn close(dir: &Path) -> io::Result<()> {
    log_file::open_private(&dir.join(CLOSED)).map(drop)
}

/// True when the closed mark is there, or the folder is gone.
pub fn closed(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir.join(CLOSED)).is_ok() || gone(dir)
}

/// True when the folder or its events file is gone: `coor wrap` ended.
pub fn gone(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir.join(EVENTS)).is_err()
}

/// Open the lock file of the single reader (mode 0600 on Unix). A missing
/// folder is an error, never a new folder.
pub fn open_reader_lock(dir: &Path) -> io::Result<File> {
    log_file::open_private_file(&dir.join(READER), true)
}

/// One full line of the events file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The byte position after the line.
    pub end: u64,
    /// The line, or `None` when it is longer than [`MAX_RECORD`].
    pub bytes: Option<Vec<u8>>,
}

/// The full lines of the events file after the position `from`. A part of
/// a line at the end waits for its line end. No file: no lines.
pub fn read(dir: &Path, from: u64) -> io::Result<Vec<Line>> {
    let mut file = match File::open(dir.join(EVENTS)) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    file.seek(SeekFrom::Start(from))?;
    let mut buf = Vec::new();
    file.take(MAX_READ).read_to_end(&mut buf)?;
    let mut lines = Vec::new();
    let mut start = 0usize;
    while let Some(at) = buf[start..].iter().position(|b| *b == b'\n') {
        let line = &buf[start..start + at];
        start += at + 1;
        lines.push(Line {
            end: from + start as u64,
            bytes: (line.len() <= MAX_RECORD).then(|| line.to_vec()),
        });
    }
    // A full read with no line end: a broken file. Skip the bytes.
    if lines.is_empty() && buf.len() as u64 == MAX_READ {
        lines.push(Line {
            end: from + MAX_READ,
            bytes: None,
        });
    }
    Ok(lines)
}

#[cfg(test)]
#[path = "handoff_tests.rs"]
pub(crate) mod tests;
