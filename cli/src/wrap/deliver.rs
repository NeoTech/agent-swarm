//! When `coor wrap` types a waiting line into the input field of the tool (NeoTech/agent-swarm#446): only into an empty, quiet field; the rules are in docs/decisions/446-coor-wrap.md.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::classify::Action;
use super::screen::Field;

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
}

impl Default for Timings {
    fn default() -> Timings {
        Timings {
            quiet: Duration::from_millis(1500),
            keys_idle: Duration::from_secs(3),
            settle: Duration::from_millis(300),
            give_up: Duration::from_secs(5),
            gap: Duration::from_secs(3),
            nudge_gap: Duration::from_secs(60),
        }
    }
}

/// What the wrapper sees at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub field: Field,
    /// The time since the last output of the tool.
    pub quiet: Duration,
    /// The time since the last key of the user.
    pub keys_idle: Duration,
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

/// The most direct messages that wait. An older one becomes a nudge.
pub const MAX_WAITING: usize = 50;

/// The lines that wait, and the state of the one that is typed now.
#[derive(Debug)]
pub struct Deliverer {
    timings: Timings,
    nudge_text: Option<String>,
    /// A line of coor itself. It goes before each other waiting line.
    notice: Option<String>,
    direct: VecDeque<String>,
    nudge: bool,
    typed_at: Option<Instant>,
    last_enter: Option<Instant>,
    last_nudge: Option<Instant>,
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
            typed_at: None,
            last_enter: None,
            last_nudge: None,
        }
    }

    /// Take the action of one monitor line.
    pub fn push(&mut self, action: Action) {
        match action {
            Action::Direct(text) => {
                self.direct.push_back(text);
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

    /// Decide the next step. Call it again after each step.
    pub fn step(&mut self, now: Instant, view: View) -> Step {
        let t = &self.timings;
        if let Some(at) = self.typed_at {
            let since = now.saturating_duration_since(at);
            if view.keys_idle < since {
                self.typed_at = None;
                return Step::GiveUp(KEY_AFTER_TEXT.into());
            }
            if view.field == Field::Text && since >= t.settle {
                self.typed_at = None;
                self.last_enter = Some(now);
                return Step::Enter;
            }
            if since > t.give_up {
                self.typed_at = None;
                return Step::GiveUp("the input field did not show the typed text".into());
            }
            return Step::Wait;
        }
        let since = |at: Option<Instant>| at.map(|at| now.saturating_duration_since(at));
        if since(self.last_enter).is_some_and(|d| d < t.gap)
            || view.field != Field::Empty
            || view.quiet < t.quiet
            || view.keys_idle < t.keys_idle
        {
            return Step::Wait;
        }
        if let Some(text) = self.notice.take().or_else(|| self.direct.pop_front()) {
            self.typed_at = Some(now);
            return Step::Type(text);
        }
        if self.nudge && since(self.last_nudge).is_none_or(|d| d >= t.nudge_gap) {
            self.nudge = false;
            if let Some(text) = self.nudge_text.clone() {
                self.typed_at = Some(now);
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
