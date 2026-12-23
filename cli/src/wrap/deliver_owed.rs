//! The owed Enter of `coor wrap` after a stall of the host (NeoTech/agent-swarm#476, #491): a late Enter when the typed line shows, the bound and the settle time after which the line counts as lost, and the Enter of a lost line that shows later alone; the rules are in docs/decisions/476-wrap-late-enter.md and 491-wrap-lost-settle.md.

use std::time::{Duration, Instant};

use super::{Deliverer, Step, View, OTHER_TEXT, SILENT_TOOL, STILL_EMPTY};
use crate::wrap::pace;
use crate::wrap::paste;
use crate::wrap::preflight::{is_level, Task};
use crate::wrap::screen::{self, Field, Typed};

impl Deliverer {
    /// Keep the time of the first output of the tool after the line was
    /// typed at `at` (#491). The loop sees only the last output, so the time
    /// is late by at most one tick.
    pub(super) fn see_output(&mut self, now: Instant, at: Instant, quiet: Duration) {
        if self.first_output.is_none() {
            self.first_output = now.checked_sub(quiet).filter(|out| *out > at);
        }
    }

    /// The step while an Enter is owed (#476). Nothing new is typed: the
    /// line can still show after a stall of the host.
    pub(super) fn owed_step(
        &mut self,
        now: Instant,
        at: Instant,
        view: &View,
        typed: Typed,
    ) -> Step {
        let since = now.saturating_duration_since(at);
        let t = &self.timings;
        if view.field == Field::Empty {
            self.empty_since.get_or_insert(now);
        } else {
            self.empty_since = None;
        }
        match (view.field, typed) {
            (Field::Text, Typed::Line) => {
                self.done();
                self.last_enter = Some(now);
                Step::LateEnter(since)
            }
            (Field::Text, Typed::Other) => {
                self.not_entered();
                Step::Lost(OTHER_TEXT.into())
            }
            _ if since <= t.owed => Step::Wait,
            // The tool wrote after the text, so the screen model is newer than
            // the text. The settle time (#491) starts at the latest of: the
            // bound, the first output after the text, and the start of the
            // empty field. A stopped tool that continues draws the empty field
            // before the typed text: the text gets this time to show.
            (Field::Empty, _) if self.first_output.is_some() => {
                let bound = at.checked_add(t.owed).unwrap_or(now);
                let start = [Some(bound), self.first_output, self.empty_since]
                    .into_iter()
                    .flatten()
                    .max()
                    .unwrap_or(now);
                if now.saturating_duration_since(start) < t.owed_settle {
                    return Step::Wait;
                }
                let (owed, settle) = (t.owed.as_secs(), t.owed_settle.as_secs());
                // The line can still show alone later: then it gets its Enter.
                self.lost = self.typed.take();
                self.not_entered();
                Step::Lost(format!(
                    "{STILL_EMPTY} in {owed} s and for {settle} s after output of the tool: \
                     the line counts as lost"
                ))
            }
            // A tool that wrote nothing since the text does not answer:
            // nothing is typed on top of the line.
            _ if self.first_output.is_none() && !self.silent_noted => {
                self.silent_noted = true;
                Step::Note(SILENT_TOOL.into())
            }
            _ => Step::Wait,
        }
    }

    /// The Enter of a line that counts as lost and shows later (#491): the
    /// field shows the typed line alone, the user pressed no key after the
    /// text, and coor typed nothing since. `None`: no step for the lost line.
    pub(super) fn lost_step(&mut self, now: Instant, view: &View) -> Option<Step> {
        let (at, line) = self.lost.as_ref()?;
        let since = now.saturating_duration_since(*at);
        if view.keys_idle < since {
            self.lost = None;
            return None;
        }
        if view.field != Field::Text
            || screen::compare(&view.text, line, self.paste_mark.as_deref()) != Typed::Line
        {
            return None;
        }
        // A lost level line waits again. This Enter gives it to the tool, so
        // the queued copy goes (#579). With no Enter, `level` brings it back.
        let copy = |text: &String| is_level(text) && screen::visible(text) == *line;
        if self.notice.front().is_some_and(copy) {
            self.level = self.notice.pop_front();
        }
        self.lost = None;
        self.last_enter = Some(now);
        Some(Step::LateEnter(since))
    }

    /// Type this line now. When no other line waits, the clock of the quiet
    /// limit stops: a line that arrives before the Enter gets a new clock.
    /// The line is as `write.rs` sends it, with no control character (#585),
    /// so the compare before Enter uses the text that the tool gets.
    pub(super) fn type_line(&mut self, now: Instant, text: String) -> Step {
        let text = paste::no_control(&text);
        self.done();
        self.lost = None;
        self.level = is_level(&text).then(|| text.clone());
        self.typed = Some((now, screen::visible(&text)));
        if self.waiting() == 0 {
            self.waits_since = None;
        }
        Step::Type(text)
    }

    /// The line is done: entered, given to the user or lost.
    pub(super) fn done(&mut self) {
        self.typed = None;
        self.owed = false;
        self.silent_noted = false;
        self.first_output = None;
        self.empty_since = None;
    }

    /// The typed line ends with no Enter. A preflight level line goes back to
    /// the front: the tool was not told the level, and each task waits for
    /// that (#541). Each other line is not typed again.
    pub(in crate::wrap) fn not_entered(&mut self) {
        self.done();
        if let Some(text) = self.level.take() {
            self.notice.push_front(text);
        }
    }

    /// The write of the typed line failed (#453): no Enter for it. It stays in
    /// the monitor log, and only a level line is typed again.
    pub fn write_failed(&mut self) {
        self.not_entered();
    }

    /// Queue a fixed line of coor itself, before each other waiting line. A
    /// notice that waits stays: an ended monitor does not hide a level.
    pub fn notice(&mut self, text: String) {
        self.notice.push_back(text);
    }

    /// True while a typed line waits for its Enter, also an owed one.
    pub(in crate::wrap) fn is_typed(&self) -> bool {
        self.typed.is_some()
    }

    /// The number of lines that wait.
    pub fn waiting(&self) -> usize {
        self.direct.len() + self.notice.len() + usize::from(self.nudge && self.nudge_text.is_some())
    }

    /// The place of the direct line that can go now. While the preflight
    /// gate holds the tasks, only a stop order can go (#541).
    pub(super) fn next_direct(&self) -> Option<usize> {
        self.direct
            .iter()
            .position(|next| next.stop || !self.hold_tasks)
    }

    /// Take the direct line that can go now, and count a task. A stop order
    /// that goes before held tasks replaces the older ones.
    pub(super) fn take_direct(&mut self) -> Option<String> {
        let next = self.direct.remove(self.next_direct()?)?;
        if !next.stop {
            self.left = self.left.wrapping_add(1);
        } else if self.hold_tasks {
            self.replaced_to_nudge();
        }
        Some(next.line)
    }

    /// A stop order arrived: a nudge replaces each older task when the stop
    /// order goes first (#541). Only the gate holds tasks, and there is no
    /// gate with the nudges off.
    pub(super) fn order_before_stop(&mut self) {
        for task in self.direct.iter_mut().filter(|task| !task.stop) {
            task.before_stop = true;
        }
    }

    /// Each held task that is older than a stop order gives a nudge: typed
    /// after the stop order, an old `GO` would undo it. The agent reads the
    /// messages in the log, in their order.
    pub(super) fn replaced_to_nudge(&mut self) {
        let before = self.direct.len();
        self.direct.retain(|task| !task.before_stop);
        let gone = before - self.direct.len();
        self.left = self.left.wrapping_add(gone as u64);
        self.nudge |= gone > 0;
    }

    /// The first direct line is not typed: it gives a nudge.
    pub(super) fn first_to_nudge(&mut self) {
        if let Some(first) = self.direct.pop_front() {
            self.left = self.left.wrapping_add(u64::from(!first.stop));
            self.nudge = true;
            self.stop_nudge |= first.stop;
        }
    }

    pub(in crate::wrap) fn set_hold_tasks(&mut self, hold: bool) {
        self.hold_tasks = hold;
    }

    /// True one time after a `GO` or a `resume`: the gate checks again (#579).
    pub(in crate::wrap) fn take_go(&mut self) -> bool {
        std::mem::take(&mut self.go)
    }

    pub(in crate::wrap) fn has_notice(&self) -> bool {
        !self.notice.is_empty()
    }

    /// The task that [`Deliverer::step`] types next (#541). `None`: no task
    /// waits, or it cannot go now: a notice goes first, a typed line is not
    /// done, or the nudge is in its gap or behind a queued line. A stop order
    /// is no task: it needs no check.
    pub(in crate::wrap) fn next_task(&mut self, now: Instant, view: &View) -> Option<Task> {
        if self.has_notice() || self.typed.is_some() {
            return None;
        }
        self.drop_old(view.clock);
        if self.direct.iter().any(|next| !next.stop) {
            return Some(Task::Queued(self.left));
        }
        let quiet = view.quiet >= self.timings.quiet;
        let nudge = self.nudge
            && !self.stop_nudge
            && self.nudge_text.is_some()
            && !pace::queued(&view.text, self.queued_hint.as_deref())
            && self.pace.ready(now, view.keys_idle, quiet);
        nudge.then_some(Task::Nudge)
    }
}
