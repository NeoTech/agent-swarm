//! When `coor wrap` types a waiting line into the input field of the tool (NeoTech/agent-swarm#446, #464, #477): only into an empty field; a direct line also during a turn; a wait for a quiet tool has a limit; the rules are in docs/decisions/446-coor-wrap.md, docs/decisions/464-wrap-type-when-busy.md and docs/decisions/477-wrap-quiet-limit.md.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::classify::{self, Action};
use super::screen::{self, Field};

/// The times of the delivery rules. Tests use short values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timings {
    /// The tool wrote nothing for this time: it does not work on a turn.
    pub quiet: Duration,
    /// The user pressed no key for this time.
    pub keys_idle: Duration,
    /// The wait between the typed text and Enter.
    pub settle: Duration,
    /// The typed text did not show after this time: no Enter.
    pub give_up: Duration,
    /// The least time between two deliveries.
    pub gap: Duration,
    /// The least time between two nudges.
    pub nudge_gap: Duration,
    /// The longest wait of a line for a quiet tool (#477), from the time a
    /// line began to wait. After it, the line needs only the other rules.
    /// `None`: no limit.
    pub quiet_limit: Option<Duration>,
}

/// The default of `quiet_limit` in `[wrap]` (#477).
pub const QUIET_LIMIT: Duration = Duration::from_secs(60);

impl Default for Timings {
    fn default() -> Timings {
        Timings {
            quiet: Duration::from_millis(1500),
            keys_idle: Duration::from_secs(3),
            settle: Duration::from_millis(300),
            give_up: Duration::from_secs(5),
            gap: Duration::from_secs(3),
            nudge_gap: Duration::from_secs(60),
            quiet_limit: Some(QUIET_LIMIT),
        }
    }
}

/// What the wrapper sees at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub field: Field,
    /// The text in the input field without white space
    /// (`screen::field_text`). Enter goes only when it is the typed line.
    pub text: String,
    /// The time since the last output of the tool.
    pub quiet: Duration,
    /// The time since the last key of the user.
    pub keys_idle: Duration,
    /// The time now, in seconds of the Unix epoch, for the age of a message.
    /// An `Instant` can stop while the host sleeps, so it is not used here.
    pub clock: i64,
}

/// What the wrapper does now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Wait,
    /// Write this text to the tool, without Enter.
    Type(String),
    /// Write Enter: the text that was typed shows in the field.
    Enter,
    /// The delivery stopped with no Enter. The text is the reason.
    GiveUp(String),
}

/// The reason of a delivery with no Enter after a key of the user.
pub const KEY_AFTER_TEXT: &str = "the user pressed a key after the text was typed";

/// The reason of no Enter when the field shows no text.
pub const NOT_SHOWN: &str = "the input field did not show the typed text";

/// The reason of no Enter when the field shows a text that is not the typed
/// line (#453): text of the tool, or a menu that looks like the field.
pub const OTHER_TEXT: &str = "the input field showed a text that is not the typed line";

/// The most direct messages that wait. An older one becomes a nudge.
pub const MAX_WAITING: usize = 50;

/// The lines that wait, and the state of the one that is typed now.
#[derive(Debug)]
pub struct Deliverer {
    timings: Timings,
    nudge_text: Option<String>,
    /// A line of coor itself. It goes before each other waiting line.
    notice: Option<String>,
    /// The direct lines, each with the broker time of its message.
    direct: VecDeque<(String, i64)>,
    nudge: bool,
    /// True: a direct line is typed also while the tool works on a turn.
    when_busy: bool,
    /// The time of the typed line, and the line as the field shows it.
    typed: Option<(Instant, String)>,
    last_enter: Option<Instant>,
    last_nudge: Option<Instant>,
    /// The time since which a line waits with no pause (#477). `None` when
    /// no line waits.
    waits_since: Option<Instant>,
}

impl Deliverer {
    /// `nudge_text` is `None` when nudges are off (`nudge = false`).
    pub fn new(timings: Timings, nudge_text: Option<String>) -> Deliverer {
        Deliverer {
            timings,
            nudge_text,
            notice: None,
            direct: VecDeque::new(),
            nudge: false,
            when_busy: false,
            typed: None,
            last_enter: None,
            last_nudge: None,
            waits_since: None,
        }
    }

    /// True: type a direct line also while the tool works on a turn (the
    /// tool writes to the screen). The quiet rule then holds only the notice
    /// and the nudge. False (the default): each line waits for a quiet tool.
    pub fn type_when_busy(mut self, on: bool) -> Deliverer {
        self.when_busy = on;
        self
    }

    /// Take the action of one monitor line.
    pub fn push(&mut self, action: Action) {
        match action {
            Action::Direct { line, sent } => {
                self.direct.push_back((line, sent));
                if self.direct.len() > MAX_WAITING {
                    self.direct.pop_front();
                    self.nudge = true;
                }
            }
            Action::Nudge => self.nudge = true,
            Action::Nothing => {}
        }
    }

    /// Queue a fixed line of coor itself, before each other waiting line.
    pub fn notice(&mut self, text: String) {
        self.notice = Some(text);
    }

    /// The number of lines that wait.
    pub fn waiting(&self) -> usize {
        self.direct.len()
            + usize::from(self.notice.is_some())
            + usize::from(self.nudge && self.nudge_text.is_some())
    }

    /// Take the next direct line that is still recent. A line that became
    /// too old while it waited is not typed: it gives a nudge.
    fn next_direct(&mut self, clock: i64) -> Option<String> {
        while let Some((line, sent)) = self.direct.pop_front() {
            if classify::recent(sent, clock) {
                return Some(line);
            }
            self.nudge = true;
        }
        None
    }

    /// The write of the typed line failed (#453): no Enter for it. The line
    /// is not typed again; it stays in the monitor log.
    pub fn write_failed(&mut self) {
        self.typed = None;
    }

    /// Decide the next step. Call it again after each step.
    pub fn step(&mut self, now: Instant, view: View) -> Step {
        let t = &self.timings;
        if let Some((at, line)) = &self.typed {
            let since = now.saturating_duration_since(*at);
            if view.keys_idle < since {
                self.typed = None;
                return Step::GiveUp(KEY_AFTER_TEXT.into());
            }
            // The field must show the typed line, not only some text (#453).
            if view.field == Field::Text && view.text == *line && since >= t.settle {
                self.typed = None;
                self.last_enter = Some(now);
                return Step::Enter;
            }
            if since > t.give_up {
                self.typed = None;
                let why = if view.field == Field::Text {
                    OTHER_TEXT
                } else {
                    NOT_SHOWN
                };
                return Step::GiveUp(why.into());
            }
            return Step::Wait;
        }
        let since = |at: Option<Instant>| at.map(|at| now.saturating_duration_since(at));
        // The clock of the quiet limit runs while lines wait (#477).
        if self.waiting() == 0 {
            self.waits_since = None;
        } else if self.waits_since.is_none() {
            self.waits_since = Some(now);
        }
        if since(self.last_enter).is_some_and(|d| d < t.gap)
            || view.field != Field::Empty
            || view.keys_idle < t.keys_idle
        {
            return Step::Wait;
        }
        // A tool can write to the screen while it waits for the user: a
        // background subagent draws its timer each second (#477). Thus a
        // line waits for a quiet tool only up to `quiet_limit`.
        let limit_passed = t
            .quiet_limit
            .zip(since(self.waits_since))
            .is_some_and(|(limit, waited)| waited >= limit);
        let idle = view.quiet >= t.quiet || limit_passed;
        let nudge_gap = t.nudge_gap;
        let last_nudge = since(self.last_nudge);
        // The notice goes first and waits for a quiet tool. A direct line
        // never goes before it. A direct line goes during a turn only with
        // `when_busy` (docs/decisions/464-wrap-type-when-busy.md).
        if !idle && (self.notice.is_some() || !self.when_busy) {
            return Step::Wait;
        }
        let notice = self.notice.take();
        if let Some(text) = notice.or_else(|| self.next_direct(view.clock)) {
            self.typed = Some((now, screen::compact(&text)));
            return Step::Type(text);
        }
        // The nudge waits for a quiet tool.
        if !idle {
            return Step::Wait;
        }
        if self.nudge && last_nudge.is_none_or(|d| d >= nudge_gap) {
            self.nudge = false;
            if let Some(text) = self.nudge_text.clone() {
                self.typed = Some((now, screen::compact(&text)));
                self.last_nudge = Some(now);
                return Step::Type(text);
            }
        }
        Step::Wait
    }
}

#[cfg(test)]
#[path = "deliver_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "deliver_limit_tests.rs"]
mod limit_tests;
