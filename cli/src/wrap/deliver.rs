//! When `coor wrap` types a waiting line into the input field of the tool (NeoTech/agent-swarm#446, #464, #451, #453, #476, #477, #486, #491): only into an empty field; a direct line also during a turn; Enter only when the field holds the typed text alone; a late Enter after a stall, a settle time before a line counts as lost (#491); a nudge goes like a direct line (a key keeps the wait for a quiet tool), with the bounds of pace.rs; the rules are in docs/decisions/446-coor-wrap.md, 464-wrap-type-when-busy.md, 451-wrap-dim-field-text.md, 453-wrap-enter-check.md, 476-wrap-late-enter.md, 491-wrap-lost-settle.md, 477-wrap-quiet-limit.md and 486-wrap-nudge-bounds.md.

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
    /// The time from the typed text after which an owed Enter can end when
    /// the field reads empty and the tool wrote output after the text. A tool
    /// that wrote nothing since keeps the Enter owed with no limit.
    pub owed: Duration,
    /// After `owed`, the time that the field must stay empty after output of
    /// the tool before the line counts as lost (#491).
    pub owed_settle: Duration,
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
            owed_settle: Duration::from_secs(5),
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

/// A direct line that waits.
#[derive(Debug, Clone)]
struct Waiting {
    line: String,
    /// The broker time of its message, in seconds of the Unix epoch.
    sent: i64,
    /// True for a stop order: the gate does not hold the line.
    stop: bool,
    /// True for a task that a nudge replaces after a newer stop order.
    before_stop: bool,
}

/// The lines that wait, and the state of the one that is typed now. The
/// wrapper keeps a copy from before a step: a held line goes back (#585).
#[derive(Debug, Clone)]
pub struct Deliverer {
    timings: Timings,
    nudge_text: Option<String>,
    /// The lines of coor itself. They go before each other waiting line.
    notice: VecDeque<String>,
    /// The direct lines that wait.
    direct: VecDeque<Waiting>,
    /// The number of direct tasks (no stop order) that left the queue (#541).
    left: u64,
    nudge: bool,
    /// The waiting nudge is for a stop order: `hold_tasks` does not hold it.
    stop_nudge: bool,
    /// True: a direct line is typed also while the tool works on a turn.
    when_busy: bool,
    /// The time of the typed line, and the line as the field shows it.
    typed: Option<(Instant, String)>,
    /// True after the give-up time: the Enter is owed.
    owed: bool,
    /// True when [`SILENT_TOOL`] was logged for the owed Enter.
    silent_noted: bool,
    /// The first output of the tool after the typed text (#491).
    first_output: Option<Instant>,
    /// The time since which the field reads empty while the Enter is owed.
    empty_since: Option<Instant>,
    /// A line that counts as lost after the settle time, until coor types
    /// again or the user presses a key: it gets Enter if it shows alone.
    lost: Option<(Instant, String)>,
    /// The paste mark of the profile (`Profile::paste_mark`).
    paste_mark: Option<String>,
    last_enter: Option<Instant>,
    /// The gap between two nudges, and the queued-line hint (#486).
    pace: Pace,
    queued_hint: Option<String>,
    /// The time since which a line waits with no pause (#477), if one waits.
    waits_since: Option<Instant>,
    hold_tasks: bool,
    go: bool,
    /// The preflight level line that is typed and has no sent Enter (#541).
    level: Option<String>,
}

impl Deliverer {
    /// `nudge_text` is `None` when nudges are off (`nudge = false`).
    pub fn new(timings: Timings, nudge_text: Option<String>) -> Deliverer {
        Deliverer {
            pace: Pace::new(timings.nudge_gap),
            queued_hint: None,
            timings,
            nudge_text,
            notice: VecDeque::new(),
            direct: VecDeque::new(),
            left: 0,
            nudge: false,
            stop_nudge: false,
            when_busy: false,
            typed: None,
            owed: false,
            silent_noted: false,
            first_output: None,
            empty_since: None,
            lost: None,
            paste_mark: None,
            last_enter: None,
            waits_since: None,
            hold_tasks: false,
            go: false,
            level: None,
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
        self.go |= matches!(action, Action::Go(_));
        let (action, stop) = action.split();
        if stop {
            self.order_before_stop();
        }
        match action {
            Action::Direct { line, sent } => {
                self.direct.push_back(Waiting {
                    line,
                    sent,
                    stop,
                    before_stop: false,
                });
                if self.direct.len() > MAX_WAITING {
                    self.first_to_nudge();
                }
            }
            Action::Nudge => {
                self.nudge = true;
                self.stop_nudge |= stop;
            }
            Action::Stop(_) | Action::Go(_) | Action::Nothing => {}
        }
    }

    /// Remove the direct lines at the front that became too old while they
    /// waited. They are not typed: they give a nudge.
    fn drop_old(&mut self, clock: i64) {
        while let Some(first) = self.direct.front() {
            if classify::recent(first.sent, clock) {
                return;
            }
            self.first_to_nudge();
        }
    }

    /// Decide the next step. Call it again after each step.
    pub fn step(&mut self, now: Instant, view: View) -> Step {
        if let Some(at) = self.typed.as_ref().map(|(at, _)| *at) {
            self.see_output(now, at, view.quiet);
        }
        if let Some((at, line)) = &self.typed {
            let (at, t) = (*at, &self.timings);
            let since = now.saturating_duration_since(at);
            // The one compare of the field text with the typed line, for the
            // Enter and for a late Enter (#451, #453, #476).
            let typed = screen::compare(&view.text, line, self.paste_mark.as_deref());
            if view.keys_idle < since {
                let owed = self.owed;
                self.not_entered();
                if owed {
                    return Step::Lost(KEY_AFTER_TEXT.into());
                }
                return Step::GiveUp(KEY_AFTER_TEXT.into());
            }
            if self.owed {
                return self.owed_step(now, at, &view, typed);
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
                    self.not_entered();
                    return Step::GiveUp(OTHER_TEXT.into());
                }
                self.owed = true;
                return Step::GiveUp(NOT_SHOWN.into());
            }
            return Step::Wait;
        }
        if let Some(late) = self.lost_step(now, &view) {
            return late;
        }
        let t = &self.timings;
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
        if self.has_notice() && !released {
            return Step::Wait;
        }
        if let Some(text) = self.notice.pop_front() {
            return self.type_line(now, text);
        }
        // A direct line goes during a turn only with `when_busy`
        // (docs/decisions/464-wrap-type-when-busy.md). A held line keeps the
        // quiet rule with no limit: its tool can lose input during a turn.
        // The lines that became too old give a nudge, which has the limit.
        self.drop_old(view.clock);
        if !quiet && !self.when_busy && self.next_direct().is_some() {
            return Step::Wait;
        }
        if let Some(text) = self.take_direct() {
            return self.type_line(now, text);
        }
        if !released || self.hold_tasks && !self.stop_nudge {
            return Step::Wait;
        }
        // A line waits in the queue of the tool: the model gets it at its
        // next step. A tool that is not quiet gets a longer gap (#486).
        if pace::queued(&view.text, self.queued_hint.as_deref()) {
            return Step::Wait;
        }
        if self.nudge && self.pace.ready(now, view.keys_idle, quiet) {
            if self.stop_nudge {
                self.replaced_to_nudge();
            }
            self.nudge = false;
            self.stop_nudge = false;
            if let Some(text) = self.nudge_text.clone() {
                self.pace.typed(now, !quiet);
                return self.type_line(now, text);
            }
        }
        Step::Wait
    }
}

#[path = "deliver_owed.rs"]
mod owed;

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

#[cfg(test)]
#[path = "deliver_settle_tests.rs"]
mod settle_tests;

#[cfg(test)]
#[path = "deliver_stop_tests.rs"]
mod stop_tests;
