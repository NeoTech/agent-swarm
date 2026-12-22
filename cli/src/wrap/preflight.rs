//! Preflight pace checks of `coor wrap` (NeoTech/agent-swarm#541): run `coor preflight --tool` before starting and before each task handed to the tool, wait on `WAIT`, and tell the tool when the level changes to or from `review-only`; format and exit codes from docs/protocol.md, section 25.

use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::preflight::{Level, Outcome};
use crate::preflight_tool::Tool;
use crate::settings::Overrides;

use super::deliver::{Deliverer, View};
use super::feed::Log;
use super::preflight_run::run_cli;

/// Fixed notice handed to the tool when preflight returns `READY review-only`
/// (matches the `coor agent run` loop prompt in `skill/coor/SKILL.md`).
pub const REVIEW_ONLY_NOTICE: &str =
    "[coor wrap] Preflight level: review-only. With review-only, take no new issue.";

/// Fixed notice when the level is `full` again after a review-only notice.
pub const FULL_NOTICE: &str =
    "[coor wrap] Preflight level: full. The review-only limit ended: you can take new issues.";

/// True for the fixed line of a level: the tool must get it before a task.
pub fn is_level(text: &str) -> bool {
    text == REVIEW_ONLY_NOTICE || text == FULL_NOTICE
}

/// Default retry wait in seconds when `WAIT` omits `retry=<s>`.
pub const DEFAULT_RETRY_S: u64 = 300;

/// The longest age of a `READY` that still permits its task. A task that
/// waits longer (the user types, a dialog shows) gets a new check.
pub const READY_LIMIT: Duration = Duration::from_secs(60);

const MAX_WAIT_S: u64 = 3600;

/// Runs `coor preflight` synchronously and returns the parsed outcome.
pub type Checker = Arc<dyn Fn() -> Outcome + Send + Sync>;

/// The task that goes to the tool next. A `READY` permits this task only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    /// The number of tasks that left the queue before this one.
    Queued(u64),
    /// The one nudge that waits in the typed delivery.
    Nudge,
}

/// What a preflight task gate decides now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    /// True: no task goes to the tool now.
    pub hold: bool,
    /// A changed level: this line goes to the tool before each task.
    pub notice: Option<&'static str>,
}

enum GateState {
    Idle,
    Checking(Task, Receiver<Outcome>),
    Ready(Task, Instant),
}

/// What the gates of the two deliveries share: a change to the typed delivery
/// keeps what the channel told and the retry time of its last `WAIT`.
struct Shared {
    /// True while the last level for the tool is review-only.
    told_review: bool,
    /// True after a `WAIT`: a review-only level is then told again.
    waited: bool,
    /// No check runs before this time.
    until: Option<Instant>,
}

/// Asynchronous per-task preflight gate shared by typed and channel delivery.
pub struct Gate {
    checker: Checker,
    state: GateState,
    shared: Arc<Mutex<Shared>>,
}

impl Gate {
    /// Start a task gate seeded with the outcome from the startup check.
    pub fn new(initial: Level, checker: Checker) -> Gate {
        Gate {
            checker,
            state: GateState::Idle,
            shared: Arc::new(Mutex::new(Shared {
                told_review: initial == Level::ReviewOnly,
                waited: false,
                until: None,
            })),
        }
    }

    /// A second gate for the same session.
    pub fn twin(&self) -> Gate {
        Gate {
            checker: Arc::clone(&self.checker),
            state: GateState::Idle,
            shared: Arc::clone(&self.shared),
        }
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Poll whether `task`, the next task, may be handed to the tool now.
    pub fn poll(
        &mut self,
        now: Instant,
        task: Option<Task>,
        note: &mut dyn FnMut(&str),
    ) -> Decision {
        let mut decision = Decision {
            hold: true,
            notice: None,
        };
        if let GateState::Checking(checked, rx) = &self.state {
            let checked = *checked;
            let outcome = match rx.try_recv() {
                Ok(outcome) => outcome,
                Err(TryRecvError::Empty) => return decision,
                Err(TryRecvError::Disconnected) => Outcome::wait("preflight check ended", Some(60)),
            };
            decision.notice = self.finish(now, checked, outcome, note);
        }
        if self.shared().until.is_some_and(|until| now < until) {
            return decision;
        }
        let Some(task) = task else {
            return decision;
        };
        if let GateState::Ready(checked, at) = self.state {
            if checked == task && now.saturating_duration_since(at) < READY_LIMIT {
                decision.hold = false;
                return decision;
            }
        }
        let (tx, rx) = mpsc::channel();
        let checker = Arc::clone(&self.checker);
        std::thread::spawn(move || {
            let _ = tx.send(checker());
        });
        self.state = GateState::Checking(task, rx);
        decision
    }

    /// Take the result of the check for `task`: the notice of a changed level.
    fn finish(
        &mut self,
        now: Instant,
        task: Task,
        outcome: Outcome,
        note: &mut dyn FnMut(&str),
    ) -> Option<&'static str> {
        match outcome {
            Outcome::Ready(level) => {
                self.state = GateState::Ready(task, now);
                let review = level == Level::ReviewOnly;
                let mut shared = self.shared();
                let told = std::mem::replace(&mut shared.told_review, review);
                let waited = std::mem::take(&mut shared.waited);
                shared.until = None;
                drop(shared);
                if review && (!told || waited) {
                    note("coor wrap: preflight READY review-only");
                    Some(REVIEW_ONLY_NOTICE)
                } else if !review && told {
                    note("coor wrap: preflight READY full");
                    Some(FULL_NOTICE)
                } else {
                    None
                }
            }
            Outcome::Wait { reason, retry } => {
                let wait_s = clamp_wait(retry);
                note(&format!(
                    "coor wrap: preflight WAIT {reason}: next try in {wait_s} s"
                ));
                self.state = GateState::Idle;
                let mut shared = self.shared();
                shared.waited = true;
                shared.until = Some(now + Duration::from_secs(wait_s));
                None
            }
        }
    }

    /// Call after handing one task to the tool so the next task runs a fresh check.
    pub fn task_handed(&mut self) {
        if matches!(self.state, GateState::Ready(..)) {
            self.state = GateState::Idle;
        }
    }
}

/// Apply task-time preflight gating to [`Deliverer`], returning whether a
/// fixed coor notice is queued ahead of tasks.
pub fn gate_pty(
    gate: Option<&mut Gate>,
    deliverer: &mut Deliverer,
    now: Instant,
    view: &View,
    note: &mut dyn FnMut(&str),
) -> bool {
    let Some(gate) = gate else {
        deliverer.set_hold_tasks(false);
        return deliverer.has_notice();
    };
    let decision = gate.poll(now, deliverer.next_task(now, view), note);
    deliverer.set_hold_tasks(decision.hold);
    if let Some(text) = decision.notice {
        deliverer.notice(text.into());
    }
    deliverer.has_notice()
}

/// The line of a check that passed with no session file of the tool.
fn not_known_yet(tool: Tool) -> String {
    format!(
        "coor wrap: the usage of {} is not known yet, because the tool has not run in this \
         folder: preflight goes on with no usage check",
        tool.name()
    )
}

/// Which checks run in a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checks {
    /// `[wrap] preflight`: the check before the start.
    pub start: bool,
    /// `[wrap] nudge`: the check before each task. With the nudges off there
    /// is no gate: each direct message goes at once, in the order of `seq`.
    pub tasks: bool,
    /// coor can give the tool a line (it has a profile).
    pub can_tell: bool,
}

/// Run initial preflight (waiting on `WAIT`) when `[wrap] preflight` is
/// enabled and `tool` is a known tool, and build the channel and pty task
/// gates of the session.
pub fn prepare(
    checks: Checks,
    tool: &str,
    home: &Path,
    overrides: &Overrides,
    log: &Log,
) -> (Option<Gate>, Option<Gate>, bool) {
    let Some(known) = checks.start.then(|| Tool::parse(tool)).flatten() else {
        return (None, None, false);
    };
    let overrides = overrides.clone();
    let home = home.to_path_buf();
    let note_log = log.clone();
    let check = move |on_terminal: bool| {
        let note = |line: &str| {
            let _ = note_log.line(line);
        };
        let checked = run_cli(known, &home, &overrides, &note);
        if checked.no_session_yet {
            let line = not_known_yet(known);
            note(&line);
            if on_terminal {
                eprintln!("{line}");
            }
        }
        checked.outcome
    };
    let mut tell = |line: &str| {
        let _ = log.line(line);
        eprintln!("{line}");
    };
    // One check can take more than a minute: the start is not silent then.
    tell(&format!(
        "coor wrap: preflight runs before the start of {}",
        known.name()
    ));
    let initial = wait_before_start(&|| check(true), checks.can_tell, &mut tell, &mut |d| {
        std::thread::sleep(d)
    });
    let review_only = initial == Level::ReviewOnly;
    if !checks.tasks {
        return (None, None, review_only);
    }
    let gate = Gate::new(initial, Arc::new(move || check(false)));
    (Some(gate.twin()), Some(gate), review_only)
}

fn clamp_wait(retry: Option<u64>) -> u64 {
    retry.unwrap_or(DEFAULT_RETRY_S).clamp(1, MAX_WAIT_S)
}

/// The line after the first `WAIT` of a start: the ways out for the user.
pub const START_HELD: &str = "coor wrap: the start is held until preflight gives READY. \
Ctrl-C ends coor wrap. 'coor preflight --tool <tool>' shows each check. \
'preflight = false' in [wrap] starts the tool with no check";

/// Wait before starting the session until `coor preflight` returns `READY`.
/// A review-only session needs its notice. When coor cannot give the tool a
/// line (`can_tell` is false), review-only holds the start as `WAIT` does.
pub fn wait_before_start(
    check: &dyn Fn() -> Outcome,
    can_tell: bool,
    log: &mut dyn FnMut(&str),
    sleep: &mut dyn FnMut(Duration),
) -> Level {
    let mut told = false;
    loop {
        let wait_s = match check() {
            Outcome::Ready(Level::ReviewOnly) if !can_tell => {
                let wait_s = clamp_wait(None);
                log(&format!(
                    "coor wrap: preflight READY review-only: the tool has no profile, so coor \
                     cannot tell it the limit: start held, next try in {wait_s} s (add \
                     [wrap.tool.<name>], or set 'preflight = false' in [wrap])"
                ));
                wait_s
            }
            Outcome::Ready(level) => {
                if level == Level::ReviewOnly {
                    log("coor wrap: preflight READY review-only: session starts review-only");
                }
                return level;
            }
            Outcome::Wait { reason, retry } => {
                let wait_s = clamp_wait(retry);
                log(&format!(
                    "coor wrap: preflight WAIT {reason}: next try in {wait_s} s"
                ));
                if !std::mem::replace(&mut told, true) {
                    log(START_HELD);
                }
                wait_s
            }
        };
        sleep(Duration::from_secs(wait_s));
    }
}

#[cfg(test)]
#[path = "preflight_tests.rs"]
mod tests;
