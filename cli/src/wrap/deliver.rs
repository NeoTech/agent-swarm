//! When `coor wrap` types a waiting line into the input field of the tool (NeoTech/agent-swarm#446, #464, #451, #453, #476, #477, #486): only into an empty field; a direct line also during a turn; Enter only when the field holds the typed text alone; a late Enter after a stall; a nudge goes like a direct line (a key keeps the wait for a quiet tool), with the bounds of pace.rs; the rules are in docs/decisions/446-coor-wrap.md, 464-wrap-type-when-busy.md, 451-wrap-dim-field-text.md, 453-wrap-enter-check.md, 476-wrap-late-enter.md, 477-wrap-quiet-limit.md and 486-wrap-nudge-bounds.md.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::classify::{self, Action};
use super::pace::{self, Pace};
use super::screen::{self, Field, Typed};

/// The times of the delivery rules. Tests use short values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timings {
    /// The tool wrote nothing for this time: it does not work on a turn.
    pub quiet: Duration,
    /// The user pressed no key for this time.
    pub keys_idle: Duration,
    /// The wait between the typed text and Enter.
    pub settle: Duration,
    /// The typed text did not show after this time: no Enter now, and the
    /// Enter is owed (a late Enter can follow).
    pub give_up: Duration,
    /// The time from the typed text after which an owed Enter ends when the
    /// field reads empty and the tool wrote output after the text. A tool
    /// that wrote nothing since keeps the Enter owed with no limit.
    pub owed: Duration,
    /// The least time between two deliveries.
    pub gap: Duration,
    /// The least time between two nudges (the base of `pace::Pace`, #486).
    pub nudge_gap: Duration,
    /// The longest wait of the notice and the nudge for a quiet tool (#477),
    /// from the time a line began to wait. After it, they need only the
    /// other rules. Zero (the default): they are typed like a direct line.
    /// A held direct line has no limit, and a tool that loses input during a
    /// turn (no `type_when_busy`) has none. `None`: no limit (the old rule).
    pub quiet_limit: Option<Duration>,
}

/// The default of `quiet_limit` in `[wrap]` (#477): no wait for a quiet
/// tool. The nudge is typed like a direct line (option 2 of the issue).
pub const QUIET_LIMIT: Duration = Duration::ZERO;

impl Default for Timings {
    fn default() -> Timings {
        Timings {
            quiet: Duration::from_millis(1500),
            keys_idle: Duration::from_secs(3),
            settle: Duration::from_millis(300),
            give_up: Duration::from_secs(5),
            owed: Duration::from_secs(60),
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
    /// The text of the field with no whitespace (`screen::read`). Enter
    /// goes only when it is the typed line and nothing else (#451, #453).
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
    /// The delivery stopped with no Enter. The text is the reason. When the
    /// reason is [`NOT_SHOWN`], the Enter is owed.
    GiveUp(String),
    /// Write Enter for a line that showed after the give-up time. The time
    /// is the time since the line was typed.
    LateEnter(Duration),
    /// An owed Enter is not sent. The text is the reason. The line stays in
    /// the field, or it is lost.
    Lost(String),
    /// Write this line to the log. Nothing goes to the tool.
    Note(String),
}

/// The reason of a delivery with no Enter after a key of the user.
pub const KEY_AFTER_TEXT: &str = "the user pressed a key after the text was typed";

/// The reason of no Enter when the field shows no text.
pub const NOT_SHOWN: &str = "the input field did not show the typed text";

/// The reason of no Enter when the field shows a text that is not the typed
/// line (#453): text of the tool, or a menu that looks like the field.
pub const OTHER_TEXT: &str = "the input field showed a text that is not the typed line";

/// The reason of an owed Enter that ends with no text in the field.
pub const STILL_EMPTY: &str = "the input field showed no text";

/// The log line when the bound of an owed Enter passed and the tool wrote
/// nothing since the typed text: the screen model can be old (#476).
pub const SILENT_TOOL: &str = "coor wrap: the Enter of the typed line stays owed: the tool \
wrote nothing since the text was typed, so nothing is typed until it writes";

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
    /// True after the give-up time: the Enter is owed.
    owed: bool,
    /// True when [`SILENT_TOOL`] was logged for the owed Enter.
    silent_noted: bool,
    /// The paste mark of the profile (`Profile::paste_mark`).
    paste_mark: Option<String>,
    last_enter: Option<Instant>,
    /// The gap between two nudges, and the queued-line hint (#486).
    pace: Pace,
    queued_hint: Option<String>,
    /// The time since which a line waits with no pause (#477). `None` when
    /// no line waits.
    waits_since: Option<Instant>,
}

impl Deliverer {
    /// `nudge_text` is `None` when nudges are off (`nudge = false`).
    pub fn new(timings: Timings, nudge_text: Option<String>) -> Deliverer {
        Deliverer {
            pace: Pace::new(timings.nudge_gap),
            queued_hint: None,
            timings,
            nudge_text,
            notice: None,
            direct: VecDeque::new(),
            nudge: false,
            when_busy: false,
            typed: None,
            owed: false,
            silent_noted: false,
            paste_mark: None,
            last_enter: None,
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

    /// The queued-line hint of the tool (`pace::queued_hint`, #486).
    pub fn queued_hint(mut self, hint: Option<String>) -> Deliverer {
        self.queued_hint = hint;
        self
    }

    /// The paste mark of the tool: a field text that starts with it is a
    /// long typed line (#476).
    pub fn paste_mark(mut self, mark: Option<String>) -> Deliverer {
        self.paste_mark = mark;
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

    /// Remove the direct lines at the front that became too old while they
    /// waited. They are not typed: they give a nudge.
    fn drop_old(&mut self, clock: i64) {
        while let Some((_, sent)) = self.direct.front() {
            if classify::recent(*sent, clock) {
                return;
            }
            self.direct.pop_front();
            self.nudge = true;
        }
    }

    /// The write of the typed line failed (#453): no Enter for it. The line
    /// is not typed again; it stays in the monitor log.
    pub fn write_failed(&mut self) {
        self.done();
    }

    /// Type this line now. When no other line waits, the clock of the quiet
    /// limit stops: a line that arrives before the Enter gets a new clock.
    fn type_line(&mut self, now: Instant, text: String) -> Step {
        self.typed = Some((now, screen::visible(&text)));
        self.owed = false;
        self.silent_noted = false;
        if self.waiting() == 0 {
            self.waits_since = None;
        }
        Step::Type(text)
    }

    /// The line is done: entered, given to the user or lost.
    fn done(&mut self) {
        self.typed = None;
        self.owed = false;
        self.silent_noted = false;
    }

    /// The step while an Enter is owed (#476). Nothing new is typed: the
    /// line can still show after a stall of the host.
    fn owed_step(&mut self, now: Instant, since: Duration, view: &View, typed: Typed) -> Step {
        match (view.field, typed) {
            (Field::Text, Typed::Line) => {
                self.done();
                self.last_enter = Some(now);
                Step::LateEnter(since)
            }
            (Field::Text, Typed::Other) => {
                self.done();
                Step::Lost(OTHER_TEXT.into())
            }
            _ if since <= self.timings.owed => Step::Wait,
            // The tool wrote after the text: the screen model is newer than
            // the text, and the field is empty. The line is lost.
            (Field::Empty, _) if view.quiet < since => {
                self.done();
                let secs = self.timings.owed.as_secs();
                Step::Lost(format!(
                    "{STILL_EMPTY} in {secs} s: the line counts as lost"
                ))
            }
            // A tool that wrote nothing since the text does not answer:
            // nothing is typed on top of the line.
            _ if view.quiet >= since && !self.silent_noted => {
                self.silent_noted = true;
                Step::Note(SILENT_TOOL.into())
            }
            _ => Step::Wait,
        }
    }

    /// Decide the next step. Call it again after each step.
    pub fn step(&mut self, now: Instant, view: View) -> Step {
        let t = &self.timings;
        if let Some((at, line)) = &self.typed {
            let since = now.saturating_duration_since(*at);
            // The one compare of the field text with the typed line, for the
            // Enter and for a late Enter (#451, #453, #476).
            let typed = screen::compare(&view.text, line, self.paste_mark.as_deref());
            if view.keys_idle < since {
                let owed = self.owed;
                self.done();
                if owed {
                    return Step::Lost(KEY_AFTER_TEXT.into());
                }
                return Step::GiveUp(KEY_AFTER_TEXT.into());
            }
            if self.owed {
                return self.owed_step(now, since, &view, typed);
            }
            // Enter only when the field holds the typed text and nothing
            // else (#451, #453): never submit text that coor did not write.
            if view.field == Field::Text && typed == Typed::Line && since >= t.settle {
                self.done();
                self.last_enter = Some(now);
                return Step::Enter;
            }
            if since > t.give_up {
                // Other text: the line stays with the user. Else the text can
                // still show late, after a stall: the Enter is owed (#476).
                if view.field == Field::Text && typed == Typed::Other {
                    self.done();
                    return Step::GiveUp(OTHER_TEXT.into());
                }
                self.owed = true;
                return Step::GiveUp(NOT_SHOWN.into());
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
        let quiet = view.quiet >= t.quiet;
        // A tool can write to the screen while it waits for the user: a
        // background subagent draws its timer each second (#477). Thus the
        // notice and the nudge wait for a quiet tool only up to
        // `quiet_limit`, by default not at all: they go like a direct line
        // (docs/decisions/477-wrap-quiet-limit.md). A tool that
        // loses input during a turn (no `when_busy`) has no limit: a line
        // that goes into a turn there is lost.
        let released = quiet
            || self.when_busy
                && t.quiet_limit
                    .zip(since(self.waits_since))
                    .is_some_and(|(limit, waited)| waited >= limit);
        // The notice goes first. A direct line never goes before it.
        if self.notice.is_some() {
            if !released {
                return Step::Wait;
            }
            let text = self.notice.take().unwrap_or_default();
            return self.type_line(now, text);
        }
        // A direct line goes during a turn only with `when_busy`
        // (docs/decisions/464-wrap-type-when-busy.md). A held line keeps the
        // quiet rule with no limit: its tool can lose input during a turn.
        // The lines that became too old give a nudge, which has the limit.
        self.drop_old(view.clock);
        if !quiet && !self.when_busy && !self.direct.is_empty() {
            return Step::Wait;
        }
        if let Some((text, _)) = self.direct.pop_front() {
            return self.type_line(now, text);
        }
        if !released {
            return Step::Wait;
        }
        // A line waits in the queue of the tool: the model gets it at its
        // next step. A tool that is not quiet gets a longer gap (#486).
        if pace::queued(&view.text, self.queued_hint.as_deref()) {
            return Step::Wait;
        }
        if self.nudge && self.pace.ready(now, view.keys_idle, quiet) {
            self.nudge = false;
            if let Some(text) = self.nudge_text.clone() {
                self.pace.typed(now, !quiet);
                return self.type_line(now, text);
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

#[cfg(test)]
#[path = "deliver_late_tests.rs"]
mod late_tests;

#[cfg(test)]
#[path = "deliver_pace_tests.rs"]
mod pace_tests;
