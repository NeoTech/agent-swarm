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
        self.pending_stuck
            .then(|| format!("a line in {PENDING_FILE} is not handled yet"))
    }

    pub(super) fn pending_file(&self) -> std::path::PathBuf {
        self.layout.root.join(PENDING_FILE)
    }

    /// Handle the lines kept at the settle limit, then delete their file.
    /// False while a kept line is not handled: the caller then takes no
    /// newer line, so an old hold cannot come after a newer `GO`, and the
    /// loop pauses ([`Loop::pending_stuck`]). A restart between the handling
    /// and the deletion handles a line again: a hold is replaced, not
    /// added, and a lost line is worse than a second inbox line.
    pub(super) fn take_pending(&mut self) -> bool {
        self.pending_stuck = !self.handle_pending();
        !self.pending_stuck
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
        // next pump, with each line after it: the order does not change.
        let lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
        let done = lines
            .iter()
            .position(|line| !self.on_line(line))
            .unwrap_or(lines.len());
        let left = &lines[done..];
        let updated = if left.is_empty() {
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

    /// One event that already waits. It is handled now, so a stopping hold
    /// or an ended monitor stops this start. The one exception is a line
    /// that needs a lease lookup (#565): it goes to [`PENDING_FILE`] at once,
    /// because the monitor can move its cursor past it when the loop took it.
    /// The next pump handles it.
    pub(super) fn take_one_at_the_limit(&mut self) {
        if self.pending_stuck {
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
    /// its cursor past it. The loop pauses and takes no newer line until a
    /// pump handled this one.
    pub(super) fn keep_failed(&mut self, text: &str) {
        if self.keep_pending(text) {
            self.pending_stuck = true;
            self.log
                .line("monitor: a line whose write failed waits for the next pump");
        }
    }

    /// Write the line to [`PENDING_FILE`]. False when it cannot. The file does
    /// not exist here: [`Loop::take_pending`] removed it before the loop took
    /// a line, and the loop takes no line after a kept one.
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
        use std::os::unix::fs::OpenOptionsExt;
        let path = self.pending_file();
        let new = path.with_extension("jsonl.new");
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&new)?;
        writeln!(file, "{lines}")?;
        file.sync_all()?;
        std::fs::rename(&new, &path)
    }
}
