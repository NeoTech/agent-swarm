//! The line kept at the settle limit of `coor agent run` (NeoTech/agent-swarm#576): a line that waits when the limit ends is handled at once, or kept on the disk when it needs a lease lookup.

use std::io::Write;

use serde_json::Value;

use super::super::holds::{self, Effect};
use super::super::record::now;
use super::super::run::Loop;
use super::{Drain, Event};

/// The file in the agent folder of the one line kept at the settle limit
/// (#576). The loop writes it as soon as it took the line from the monitor,
/// and the next pump (also after a restart) handles it first.
pub const PENDING_FILE: &str = "pending.jsonl";

/// The state of the kept lines in the loop (#576).
#[derive(Debug, Default)]
pub struct Kept {
    /// A kept line is not handled: the loop pauses, and each newer line
    /// goes to [`Kept::later`].
    pub stuck: bool,
    /// The seq of each kept line that this process handled. A retry of the
    /// pending file and a replay of the monitor skip it (review 4 of PR #580).
    pub done: std::collections::HashSet<u64>,
    /// The lines whose write to [`PENDING_FILE`] failed too (a full or a
    /// read-only disk, review 6 of PR #580), oldest first. The next pump
    /// handles them before the file and before a newer line.
    pub queued: Vec<String>,
    /// The lines that the monitor sent while a kept line was not handled,
    /// oldest first (review 8 of PR #580). The loop keeps taking events, so
    /// the monitor thread does not stop and its heartbeat renews the leases.
    /// They are handled after [`Kept::queued`] and [`PENDING_FILE`].
    pub later: std::collections::VecDeque<String>,
}

/// The most lines in [`Kept::later`]. A message body is at most 8 KiB
/// (`MAX_BODY_BYTES` of the broker), so the list stays under some tens of
/// MiB. A line after the limit is not kept, and the log names its seq.
pub const LATER_MAX: usize = 4096;

#[cfg(test)]
thread_local! {
    /// Tests: the update of [`PENDING_FILE`] fails after its lines were handled.
    pub(super) static FAIL_UPDATE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn fail_update() -> bool {
    FAIL_UPDATE.with(std::cell::Cell::get)
}

#[cfg(not(test))]
fn fail_update() -> bool {
    false
}

/// True when `event` stops the start with no lease lookup (#576).
/// `own` is false: a HOLD on `#N` that is not direct needs the broker, and
/// this check does not call it.
#[cfg(test)]
pub(super) fn stops_at_the_limit(event: &Event, me: &str) -> bool {
    match event {
        Event::Ended(_) => true,
        Event::Note(_) => false,
        Event::Line(text) => {
            dry_apply(text, me).is_some_and(|(effect, _)| matches!(effect, Effect::Stop(_)))
        }
    }
}

/// True when the line needs a lease lookup at the broker: a HOLD on `#N`
/// that is not direct (#565). Each other line is handled with no broker call.
fn needs_lease_lookup(text: &str, me: &str) -> bool {
    dry_apply(text, me).is_some_and(|(_, asked)| asked)
}

/// True when the line is a HOLD, STOP, FREEZE, GO or UNFREEZE for this agent.
fn is_hold_line(text: &str, me: &str) -> bool {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|value| holds::parse(&value, me, now()))
        .is_some_and(|msg| {
            matches!(
                msg.word.as_str(),
                "HOLD" | "STOP" | "FREEZE" | "GO" | "UNFREEZE"
            )
        })
}

/// The broker seq of a message line. One agent reads one channel, so the
/// seq names one message.
fn seq_of(text: &str) -> Option<u64> {
    serde_json::from_str::<Value>(text)
        .ok()?
        .get("seq")?
        .as_u64()
}

/// The effect of one line on an empty hold table, and whether the table
/// asked for a lease lookup.
fn dry_apply(text: &str, me: &str) -> Option<(Effect, bool)> {
    let value = serde_json::from_str::<Value>(text).ok()?;
    let msg = holds::parse(&value, me, now())?;
    let asked = std::cell::Cell::new(false);
    let mut dry = holds::Holds::default();
    let effect = dry.apply(
        me,
        &msg,
        &|_| {
            asked.set(true);
            false
        },
        now(),
    );
    Some((effect, asked.get()))
}

impl Loop<'_> {
    /// The pause reason while a kept line is not handled (#576).
    pub(in super::super) fn pending_pause(&self) -> Option<String> {
        self.kept
            .stuck
            .then(|| format!("a line in {PENDING_FILE} is not handled yet"))
    }

    pub(super) fn pending_file(&self) -> std::path::PathBuf {
        self.layout.root.join(PENDING_FILE)
    }

    /// Handle the lines kept at the settle limit, then delete their file.
    /// False while a kept line is not handled: a newer line then waits in
    /// [`Kept::later`], so an old hold cannot come after a newer `GO`, and
    /// the loop pauses ([`Kept::stuck`]). In one process each kept line
    /// is handled one time ([`Kept::done`]). A restart between the
    /// handling and the deletion handles a line again: a hold is replaced,
    /// not added, and the inbox does not take a record that it has already
    /// ([`append_record`], review 7 of PR #580).
    pub(super) fn take_pending(&mut self) -> bool {
        self.kept.stuck = !(self.handle_queued() && self.handle_pending() && self.handle_later());
        !self.kept.stuck
    }

    /// Keep a line that the monitor sent while a kept line is not handled
    /// (review 8 of PR #580). After [`LATER_MAX`] lines, a line is not
    /// kept: the log says so and names its seq. A hold line is always kept,
    /// so a full list does not lift a FREEZE (PR #580, ruling at f0fbc47c).
    pub(super) fn keep_later(&mut self, text: String) {
        if self.kept.later.len() < LATER_MAX || is_hold_line(&text, &self.me) {
            self.kept.later.push_back(text);
            return;
        }
        let seq = seq_of(&text).map_or_else(|| "with no seq".to_string(), |s| format!("seq {s}"));
        self.log.line(&format!(
            "monitor: LOST {seq}: {LATER_MAX} lines wait behind a line that is \
             not handled; this line is not kept and does not go to the inbox"
        ));
    }

    /// Handle the lines of [`Kept::later`], oldest first. False while one of
    /// them is not handled: it and each line after it stay.
    fn handle_later(&mut self) -> bool {
        // As in [`Loop::handle_queued`]: the retry of an UNFREEZE finds no
        // hold in the table and writes nothing (PR #580, ruling at f0fbc47c).
        if !self.kept.later.is_empty() && !self.save_holds() {
            return false;
        }
        while let Some(line) = self.kept.later.pop_front() {
            if !self.handle_kept(&line) {
                self.kept.later.push_front(line);
                return false;
            }
        }
        true
    }

    /// Handle the lines kept in memory only ([`Kept::queued`]), oldest
    /// first. False while one of them is not handled: it and each line
    /// after it stay. They are older than each line in [`PENDING_FILE`]:
    /// while a kept line is not handled, a newer line goes to
    /// [`Kept::later`], not to the file.
    fn handle_queued(&mut self) -> bool {
        // As in [`Loop::handle_pending`]: the retry of an UNFREEZE finds no
        // hold in the table and writes nothing, so the table of the failed
        // try is written first (review 7 of PR #580).
        if !self.kept.queued.is_empty() && !self.save_holds() {
            return false;
        }
        let queued = std::mem::take(&mut self.kept.queued);
        let done = queued
            .iter()
            .position(|line| !self.handle_kept(line))
            .unwrap_or(queued.len());
        self.kept.queued = queued[done..].to_vec();
        self.kept.queued.is_empty()
    }

    fn handle_pending(&mut self) -> bool {
        let path = self.pending_file();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return true,
            Err(err) => {
                self.log
                    .line(&format!("cannot read {}: {err}", path.display()));
                return false;
            }
        };
        // The retry of a GO finds no hold in the table and writes nothing, so
        // the table of the failed try is written first.
        if !self.save_holds() {
            return false;
        }
        // A line whose holds or inbox write failed stays in the file for the
        // next pump, with each line after it: the order does not change. A
        // line that this process handled already is not handled again when
        // the update of the file failed (review 4 of PR #580).
        let lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
        let done = lines
            .iter()
            .position(|line| !self.handle_kept(line))
            .unwrap_or(lines.len());
        let left = &lines[done..];
        let updated = if fail_update() {
            Err(std::io::Error::other("test: the update fails"))
        } else if left.is_empty() {
            std::fs::remove_file(&path)
        } else {
            self.write_pending(&left.join("\n"))
        };
        if let Err(err) = updated {
            self.log
                .line(&format!("cannot update {}: {err}", path.display()));
            return false;
        }
        left.is_empty()
    }

    /// Handle one kept line one time in this process. False when its write
    /// failed. Its seq goes into [`Kept::done`].
    fn handle_kept(&mut self, line: &str) -> bool {
        let seq = seq_of(line);
        if seq.is_some_and(|seq| self.kept.done.contains(&seq)) {
            return true;
        }
        let handled = self.on_line(line);
        if let (true, Some(seq)) = (handled, seq) {
            self.kept.done.insert(seq);
        }
        handled
    }

    /// True when a line of the monitor is a kept line that this process
    /// handled: the monitor did not keep its cursor past it and sends it
    /// again (review 4 of PR #580).
    pub(super) fn handled_as_kept(&self, line: &str) -> bool {
        let Some(seq) = seq_of(line).filter(|seq| self.kept.done.contains(seq)) else {
            return false;
        };
        self.log.line(&format!(
            "monitor: seq {seq} came from {PENDING_FILE} already; ignored"
        ));
        true
    }

    /// One event that already waits. It is handled now, so a stopping hold
    /// or an ended monitor stops this start. The one exception is a line
    /// that needs a lease lookup (#565): it goes to [`PENDING_FILE`] at once,
    /// because the monitor can move its cursor past it when the loop took it.
    /// The next pump handles it.
    pub(super) fn take_one_at_the_limit(&mut self) {
        if self.kept.stuck {
            return;
        }
        let Ok(event) = self.events.try_recv() else {
            return;
        };
        if let Event::Line(text) = &event {
            if needs_lease_lookup(text, &self.me) && self.keep_pending(text) {
                self.log
                    .line("monitor: a HOLD on an issue waits for the next pump");
                return;
            }
        }
        self.handle(event);
        self.beat();
    }

    /// Keep a line whose holds or inbox write failed: the monitor can move
    /// its cursor past it. The loop pauses, and each newer line waits in
    /// [`Kept::later`] until a pump handled this one. When [`PENDING_FILE`] cannot be written either,
    /// the line stays in memory ([`Kept::queued`], review 6 of PR #580).
    pub(super) fn keep_failed(&mut self, text: &str) {
        self.kept.stuck = true;
        if self.keep_pending(text) {
            self.log
                .line("monitor: a line whose write failed waits for the next pump");
        } else {
            self.kept.queued.push(text.to_string());
            self.log.line(
                "monitor: a line whose write failed waits in memory for the next pump; \
                 a restart before then loses it",
            );
        }
    }

    /// Write the line to [`PENDING_FILE`]. False when it cannot. The file does
    /// not exist here: [`Loop::take_pending`] removed it before the loop took
    /// a line, and a line after a kept one goes to [`Kept::later`].
    fn keep_pending(&self, text: &str) -> bool {
        let written = self.write_pending(text);
        if let Err(err) = &written {
            self.log.line(&format!(
                "cannot write {}: {err}",
                self.pending_file().display()
            ));
        }
        written.is_ok()
    }

    /// A new file, then a rename: a crash keeps the old file whole.
    fn write_pending(&self, lines: &str) -> std::io::Result<()> {
        let path = self.pending_file();
        let new = path.with_extension("jsonl.new");
        let mut file = private_options()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&new)?;
        writeln!(file, "{lines}")?;
        file.sync_all()?;
        // Windows does not rename an open file in each case.
        drop(file);
        std::fs::rename(&new, &path)
    }
}

/// The options of a file that only the user reads: mode 600 on Unix. On
/// Windows the file gets the access list of the agent folder.
fn private_options() -> std::fs::OpenOptions {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

#[cfg(test)]
thread_local! {
    /// Tests: the next inbox write writes this many bytes, then fails (a full
    /// disk or a file size limit, review 5 of PR #580).
    pub(super) static PART_WRITE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Write `record` to `file`, or only a part of it when a test asks for that.
fn write_record(file: &mut std::fs::File, record: &[u8]) -> std::io::Result<()> {
    #[cfg(test)]
    if let Some(part) = PART_WRITE.with(std::cell::Cell::take) {
        file.write_all(&record[..part.min(record.len())])?;
        return Err(std::io::Error::other("the test stops the write"));
    }
    file.write_all(record)
}

/// Append `line` and a newline to `path` as one whole record (#576). A write
/// that fails after a part of the record (a full disk, a file size limit) is
/// cut back to the old length, so a retry does not add the line after a part
/// of it (review 5 of PR #580). A record that the file has already is not
/// added again: a restart after the inbox write and before the update of
/// [`PENDING_FILE`] handles the kept line again (review 7 of PR #580). Each
/// record has the broker seq, so two equal records are one message.
pub(super) fn append_record(path: &std::path::Path, line: &str) -> std::io::Result<()> {
    match std::fs::read(path) {
        Ok(text)
            if text
                .split(|b| *b == b'\n')
                .any(|old| old == line.as_bytes()) =>
        {
            return Ok(());
        }
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    let mut file = private_options().create(true).append(true).open(path)?;
    let before = file.metadata()?.len();
    let Err(err) = write_record(&mut file, format!("{line}\n").as_bytes()) else {
        return Ok(());
    };
    // On Windows a file that is open for append only cannot be cut (#676).
    let cut = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|whole| whole.set_len(before));
    match cut {
        Ok(()) => Err(err),
        Err(cut) => Err(std::io::Error::new(
            err.kind(),
            format!("{err}; the part of the line stays in the file: {cut}"),
        )),
    }
}
