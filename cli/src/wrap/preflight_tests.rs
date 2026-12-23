//! Unit tests for `wrap::preflight` (NeoTech/agent-swarm#541): startup wait/retry, a `READY` for one task only and for a limited time, and the notices of a changed level.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use std::collections::VecDeque;
use std::sync::Mutex;

use super::*;
use crate::wrap::classify::Action;
use crate::wrap::deliver::{Step, Timings};
use crate::wrap::screen::Field;

const HOLD: Decision = Decision {
    hold: true,
    notice: None,
};
const ALLOW: Decision = Decision {
    hold: false,
    notice: None,
};

fn allow(notice: &'static str) -> Decision {
    Decision {
        hold: false,
        notice: Some(notice),
    }
}

/// Each check takes the next result. A check too many ends its thread, and
/// the gate then shows a WAIT.
fn seq_checker(items: Vec<Outcome>) -> Checker {
    let queue = Mutex::new(VecDeque::from(items));
    Arc::new(move || queue.lock().unwrap().pop_front().unwrap())
}

const FULL: Outcome = Outcome::Ready(Level::Full);
const REVIEW: Outcome = Outcome::Ready(Level::ReviewOnly);

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// Poll until no check runs.
fn poll_until(
    gate: &mut Gate,
    now: Instant,
    task: Option<Task>,
    notes: &mut Vec<String>,
) -> Decision {
    for _ in 0..1000 {
        let decision = gate.poll(now, task, &mut |s| notes.push(s.to_string()));
        if !matches!(gate.state, GateState::Checking(..)) {
            return decision;
        }
        assert_eq!(decision, HOLD);
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("checker thread did not finish");
}

#[test]
fn wait_before_start_retries_logs_and_returns_level() {
    let checker = seq_checker(vec![
        Outcome::wait("pace: over", Some(12)),
        Outcome::wait("broker unreachable", None),
        REVIEW,
    ]);
    let mut logs = Vec::new();
    let mut slept = Vec::new();
    let level = wait_before_start(
        &*checker,
        true,
        &mut |line| logs.push(line.to_string()),
        &mut |d| slept.push(d.as_secs()),
    );
    assert_eq!(level, Level::ReviewOnly);
    assert_eq!(slept, [12, DEFAULT_RETRY_S]);
    assert_eq!(
        logs,
        [
            "coor wrap: preflight WAIT pace: over: next try in 12 s",
            START_HELD,
            "coor wrap: preflight WAIT broker unreachable: next try in 300 s",
            "coor wrap: preflight READY review-only: session starts review-only",
        ]
    );
}

#[test]
fn review_only_holds_the_start_of_a_tool_that_coor_cannot_tell() {
    let checker = seq_checker(vec![REVIEW, FULL]);
    let mut logs = Vec::new();
    let mut slept = Vec::new();
    let level = wait_before_start(
        &*checker,
        false,
        &mut |line| logs.push(line.to_string()),
        &mut |d| slept.push(d.as_secs()),
    );
    assert_eq!(level, Level::Full);
    assert_eq!(slept, [DEFAULT_RETRY_S]);
    assert_eq!(logs.len(), 1, "{logs:?}");
    assert!(
        logs[0].contains("start held, next try in 300 s"),
        "{logs:?}"
    );
}

#[test]
fn gate_transitions_through_full_review_only_and_wait() {
    let wait = Outcome::wait("usage: 96%", Some(20));
    let checker = seq_checker(vec![REVIEW, REVIEW, wait, REVIEW, FULL, FULL]);
    let mut gate = Gate::new(Level::Full, checker);
    let mut notes = Vec::new();
    let t0 = Instant::now();
    let task = |n| Some(Task::Queued(n));

    // No task: no check runs.
    assert_eq!(poll_until(&mut gate, t0, None, &mut notes), HOLD);
    // Task 0 enters review-only: one notice.
    let first = poll_until(&mut gate, t0, task(0), &mut notes);
    assert_eq!(first, allow(REVIEW_ONLY_NOTICE));
    gate.task_handed();
    // Task 1 stays in review-only: no second notice.
    assert_eq!(poll_until(&mut gate, t0, task(1), &mut notes), ALLOW);
    gate.task_handed();
    // Task 2 hits WAIT: held until t0 + 20 s.
    assert_eq!(poll_until(&mut gate, t0, task(2), &mut notes), HOLD);
    assert_eq!(
        poll_until(&mut gate, t0 + secs(19), task(2), &mut notes),
        HOLD
    );
    let after = poll_until(&mut gate, t0 + secs(20), task(2), &mut notes);
    assert_eq!(after, allow(REVIEW_ONLY_NOTICE), "told again after a WAIT");
    gate.task_handed();
    // Task 3 is at full again: the tool is told that the limit ended.
    let lifted = poll_until(&mut gate, t0 + secs(21), task(3), &mut notes);
    assert_eq!(lifted, allow(FULL_NOTICE));
    gate.task_handed();
    assert_eq!(
        poll_until(&mut gate, t0 + secs(22), task(4), &mut notes),
        ALLOW
    );
    assert_eq!(
        notes,
        [
            "coor wrap: preflight READY review-only",
            "coor wrap: preflight WAIT usage: 96%: next try in 20 s",
            "coor wrap: preflight READY review-only",
            "coor wrap: preflight READY full",
        ]
    );
}

#[test]
fn a_review_only_start_is_not_told_twice_and_ends_after_a_wait() {
    let wait = Outcome::wait("usage: 96%", Some(5));
    let checker = seq_checker(vec![REVIEW, wait, FULL]);
    let mut gate = Gate::new(Level::ReviewOnly, checker);
    let (mut notes, t0) = (Vec::new(), Instant::now());
    let mut poll =
        |gate: &mut Gate, at, n| poll_until(gate, t0 + secs(at), Some(Task::Queued(n)), &mut notes);
    assert_eq!(poll(&mut gate, 0, 0), ALLOW);
    gate.task_handed();
    assert_eq!(poll(&mut gate, 1, 1), HOLD);
    assert_eq!(poll(&mut gate, 6, 1), allow(FULL_NOTICE));
}

#[test]
fn a_ready_permits_its_own_task_only_and_for_a_limited_time() {
    let wait = || Outcome::wait("usage: 96%", Some(5));
    let (mut notes, t0) = (Vec::new(), Instant::now());

    let mut gate = Gate::new(Level::Full, seq_checker(vec![FULL, wait()]));
    let nudge = Some(Task::Nudge);
    assert_eq!(poll_until(&mut gate, t0, nudge, &mut notes), ALLOW);
    // The nudge did not go. A direct task needs its own check.
    let direct = poll_until(&mut gate, t0 + secs(1), Some(Task::Queued(0)), &mut notes);
    assert_eq!(direct, HOLD);
    assert_eq!(notes.len(), 1, "{notes:?}");

    let mut gate = Gate::new(Level::Full, seq_checker(vec![FULL, wait()]));
    assert_eq!(poll_until(&mut gate, t0, nudge, &mut notes), ALLOW);
    let near = t0 + READY_LIMIT - secs(1);
    assert_eq!(poll_until(&mut gate, near, nudge, &mut notes), ALLOW);
    let late = poll_until(&mut gate, t0 + READY_LIMIT, nudge, &mut notes);
    assert_eq!(late, HOLD, "an old READY needs a new check");
}

#[test]
fn a_twin_gate_knows_what_the_other_gate_told() {
    let checker = seq_checker(vec![REVIEW, FULL]);
    let mut channel = Gate::new(Level::Full, checker);
    let mut typed = channel.twin();
    let (mut notes, t0) = (Vec::new(), Instant::now());
    let task = Some(Task::Queued(0));
    let first = poll_until(&mut channel, t0, task, &mut notes);
    assert_eq!(first, allow(REVIEW_ONLY_NOTICE));
    let second = poll_until(&mut typed, t0, task, &mut notes);
    assert_eq!(second, allow(FULL_NOTICE));
}

/// Review of PR 557: the typed gate asked again at once after the fallback.
#[test]
fn a_twin_gate_keeps_the_retry_time_and_the_wait_of_the_other_gate() {
    let wait = Outcome::wait("usage: 96%", Some(300));
    let mut channel = Gate::new(Level::ReviewOnly, seq_checker(vec![wait, REVIEW]));
    let mut typed = channel.twin();
    let (mut notes, t0) = (Vec::new(), Instant::now());
    let task = Some(Task::Queued(0));
    assert_eq!(poll_until(&mut channel, t0, task, &mut notes), HOLD);
    for at in [1, 299] {
        assert_eq!(
            typed.poll(t0 + secs(at), task, &mut |s| notes.push(s.into())),
            HOLD
        );
        assert!(matches!(typed.state, GateState::Idle), "no check at {at} s");
    }
    let after = poll_until(&mut typed, t0 + secs(300), task, &mut notes);
    assert_eq!(after, allow(REVIEW_ONLY_NOTICE), "told again after a WAIT");
}

/// An empty field of a quiet tool, with no key for a long time.
fn view(clock: i64) -> View {
    View {
        field: Field::Empty,
        text: String::new(),
        quiet: secs(100),
        keys_idle: secs(100_000),
        clock,
    }
}

/// The finding of #557: a nudge in its gap kept a `READY`, and a direct
/// task that came later used it.
#[test]
fn a_nudge_in_its_gap_leaves_no_ready_for_a_later_direct_task() {
    let wait = Outcome::wait("usage: 96%", Some(5));
    let mut gate = Gate::new(Level::Full, seq_checker(vec![FULL, wait]));
    let mut deliverer = Deliverer::new(Timings::default(), Some("NUDGE".into()));
    let (mut notes, t0) = (Vec::new(), Instant::now());
    let mut tick = |gate: &mut Gate, deliverer: &mut Deliverer, at: u64| {
        let now = t0 + secs(at);
        for _ in 0..1000 {
            let mut note = |s: &str| notes.push(s.to_string());
            gate_pty(Some(gate), deliverer, now, &view(1_000), &mut note);
            if !matches!(gate.state, GateState::Checking(..)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let step = deliverer.step(now, view(1_000));
        if matches!(step, Step::Type(_)) {
            gate.task_handed();
        }
        step
    };
    deliverer.push(Action::Nudge);
    let first = tick(&mut gate, &mut deliverer, 0);
    assert_eq!(first, Step::Type("NUDGE".into()));
    deliverer.write_failed();
    // The second nudge is in its gap: no check runs for it.
    deliverer.push(Action::Nudge);
    assert_eq!(tick(&mut gate, &mut deliverer, 10), Step::Wait);
    assert!(matches!(gate.state, GateState::Idle));
    // The direct task gets its own check, and that check is a WAIT.
    let line = "[coor direct · from boss · seq 3 · t] do it".to_string();
    deliverer.push(Action::Direct { line, sent: 1_000 });
    assert_eq!(tick(&mut gate, &mut deliverer, 11), Step::Wait);
    assert_eq!(gate.shared().until, Some(t0 + secs(16)));
}

/// The field shows this text, and the user pressed a key `idle` seconds ago.
fn shows(text: &str, idle: u64) -> View {
    View {
        field: if text.is_empty() {
            Field::Empty
        } else {
            Field::Text
        },
        text: crate::wrap::screen::visible(text),
        keys_idle: secs(idle),
        ..view(1_000)
    }
}

#[test]
fn a_level_notice_stays_when_the_monitor_ends() {
    let mut deliverer = Deliverer::new(Timings::default(), None);
    deliverer.notice(REVIEW_ONLY_NOTICE.into());
    deliverer.notice("ENDED".into());
    let t0 = Instant::now();
    for (at, text) in [(0, REVIEW_ONLY_NOTICE), (10, "ENDED")] {
        let step = deliverer.step(t0 + secs(at), view(0));
        assert_eq!(step, Step::Type(text.into()));
        let enter = deliverer.step(t0 + secs(at + 1), shows(text, 100));
        assert_eq!(enter, Step::Enter);
    }
    assert_eq!(deliverer.waiting(), 0);
}

/// Review of PR 557: the user cleared the typed level line before the Enter,
/// and the task went without it.
#[test]
fn a_level_line_with_no_enter_is_typed_again_before_the_task() {
    let line = "[coor direct · from boss · seq 3 · t] do it".to_string();
    // How the typed line ends with no Enter, at 1 s after it was typed.
    type End = fn(&mut Deliverer, Instant);
    let ends: [(&str, End); 4] = [
        ("cleared by the user", |d, at| {
            let step = d.step(at, shows("", 0));
            assert!(matches!(step, Step::GiveUp(_)), "{step:?}");
        }),
        ("other text", |d, at| {
            let step = d.step(at + secs(5), shows("mine", 100));
            assert!(matches!(step, Step::GiveUp(_)), "{step:?}");
        }),
        ("a failed write", |d, _| d.write_failed()),
        ("a key just before the Enter", |d, at| {
            assert_eq!(d.step(at, shows(REVIEW_ONLY_NOTICE, 100)), Step::Enter);
            d.not_entered();
        }),
    ];
    for (name, end) in ends {
        let mut d = Deliverer::new(Timings::default(), None);
        d.push(Action::Direct {
            line: line.clone(),
            sent: 1_000,
        });
        d.notice(REVIEW_ONLY_NOTICE.into());
        let t0 = Instant::now();
        let level = Step::Type(REVIEW_ONLY_NOTICE.into());
        assert_eq!(d.step(t0, view(1_000)), level, "{name}");
        end(&mut d, t0 + secs(1));
        // No task is next while the level waits, so no check runs for one.
        assert_eq!(d.next_task(t0 + secs(20), &view(1_000)), None, "{name}");
        assert_eq!(d.step(t0 + secs(20), view(1_000)), level, "{name}");
        let enter = d.step(t0 + secs(21), shows(REVIEW_ONLY_NOTICE, 100));
        assert_eq!(enter, Step::Enter, "{name}");
        let task = d.step(t0 + secs(30), view(1_000));
        assert_eq!(task, Step::Type(line.clone()), "{name}");
    }
}

#[path = "preflight_case_tests.rs"]
pub(super) mod case_tests;
