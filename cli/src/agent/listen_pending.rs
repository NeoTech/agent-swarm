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
    pub(super) fn pending_file(&self) -> std::path::PathBuf {
        self.layout.root.join(PENDING_FILE)
    }

    /// Handle the line kept at the settle limit, then delete its file. A
    /// restart between the two handles the line again: a hold is replaced,
    /// not added, and a lost line is worse than a second inbox line.
    pub(super) fn take_pending(&mut self) {
        let path = self.pending_file();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
            Err(err) => {
                self.log
                    .line(&format!("cannot read {}: {err}", path.display()));
                return;
            }
        };
        for line in text.lines().filter(|l| !l.is_empty()) {
            self.on_line(line);
        }
        if let Err(err) = std::fs::remove_file(&path) {
            self.log
                .line(&format!("cannot delete {}: {err}", path.display()));
        }
    }

    /// One event that already waits. It is handled now, so a stopping hold
    /// or an ended monitor stops this start. The one exception is a line
    /// that needs a lease lookup (#565): it goes to [`PENDING_FILE`] at once,
    /// because the monitor can move its cursor past it when the loop took it.
    /// The next pump handles it.
    pub(super) fn take_one_at_the_limit(&mut self) {
        let Ok(event) = self.events.try_recv() else {
            return;
        };
        if let Event::Line(text) = &event {
            if needs_lease_lookup(text, &self.me) && self.keep_pending(text) {
                return;
            }
        }
        self.handle(event);
        self.beat();
    }

    /// Write the line to [`PENDING_FILE`]. False when it cannot: the caller
    /// then handles the line now, with the lookup, so it is not lost.
    fn keep_pending(&self, text: &str) -> bool {
        let path = self.pending_file();
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let written = options
            .open(&path)
            .and_then(|mut file| writeln!(file, "{text}").and_then(|()| file.sync_all()));
        match written {
            Ok(()) => {
                self.log
                    .line("monitor: a HOLD on an issue waits for the next pump");
                true
            }
            Err(err) => {
                self.log
                    .line(&format!("cannot write {}: {err}", path.display()));
                false
            }
        }
    }
}
