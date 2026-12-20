//! Unit tests for `wrap::preflight` (NeoTech/agent-swarm#541): startup wait/retry, per-task gate transitions, `review-only` notice, and `coor preflight` output parsing.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;

fn seq_checker(items: Vec<Outcome>) -> Checker {
    let queue = Arc::new(Mutex::new(VecDeque::from(items)));
    Arc::new(move || queue.lock().unwrap().pop_front().unwrap())
}

fn poll_until(gate: &mut Gate, now: Instant, has_task: bool, notes: &mut Vec<String>) -> Decision {
    for _ in 0..100 {
        let mut log = |s: &str| notes.push(s.to_string());
        let decision = gate.poll(now, has_task, &mut log);
        if decision != Decision::Hold || !matches!(gate.state, GateState::Checking(_)) {
            return decision;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("checker thread did not finish");
}

#[test]
fn wait_before_start_retries_logs_and_returns_level() {
    let checker = seq_checker(vec![
        Outcome::wait("pace: over", Some(12)),
        Outcome::wait("broker unreachable", None),
        Outcome::Ready(Level::ReviewOnly),
    ]);
    let mut logs = Vec::new();
    let mut slept = Vec::new();
    let level = wait_before_start(
        &*checker,
        &mut |line| logs.push(line.to_string()),
        &mut |d| slept.push(d.as_secs()),
    );
    assert_eq!(level, Level::ReviewOnly);
    assert_eq!(slept, [12, DEFAULT_RETRY_S]);
    assert_eq!(
        logs,
        [
            "coor wrap: preflight WAIT pace: over: next try in 12 s",
            "coor wrap: preflight WAIT broker unreachable: next try in 300 s",
            "coor wrap: preflight READY review-only: session starts review-only",
        ]
    );
}

#[test]
fn gate_transitions_through_full_review_only_and_wait() {
    let checker = seq_checker(vec![
        Outcome::Ready(Level::ReviewOnly),
        Outcome::Ready(Level::ReviewOnly),
        Outcome::Wait {
            reason: "usage: 96%".into(),
            retry: Some(20),
        },
        Outcome::Ready(Level::ReviewOnly),
        Outcome::Ready(Level::Full),
    ]);
    let mut gate = Gate::new(Level::Full, checker);
    let mut notes = Vec::new();
    let t0 = Instant::now();

    // No task queued -> allowed immediately without running preflight.
    assert_eq!(
        poll_until(&mut gate, t0, false, &mut notes),
        Decision::Allow {
            review_notice: false
        }
    );

    // Task 1 enters review-only -> emits notice once.
    assert_eq!(
        poll_until(&mut gate, t0, true, &mut notes),
        Decision::Allow {
            review_notice: true
        }
    );
    gate.task_handed();

    // Task 2 stays in review-only -> no duplicate notice.
    assert_eq!(
        poll_until(&mut gate, t0, true, &mut notes),
        Decision::Allow {
            review_notice: false
        }
    );
    gate.task_handed();

    // Task 3 hits WAIT -> held until t0 + 20 s.
    assert_eq!(poll_until(&mut gate, t0, true, &mut notes), Decision::Hold);
    assert_eq!(
        poll_until(&mut gate, t0 + Duration::from_secs(19), true, &mut notes),
        Decision::Hold
    );
    // At t0 + 20 s, retry runs and returns READY review-only -> notifies after WAIT.
    assert_eq!(
        poll_until(&mut gate, t0 + Duration::from_secs(20), true, &mut notes),
        Decision::Allow {
            review_notice: true
        }
    );
    gate.task_handed();

    // Task 4 recovers to READY full -> logs READY full, no review notice.
    assert_eq!(
        poll_until(&mut gate, t0 + Duration::from_secs(21), true, &mut notes),
        Decision::Allow {
            review_notice: false
        }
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
fn gate_seeded_with_review_only_does_not_repeat_notice_for_first_task() {
    let checker = seq_checker(vec![Outcome::Ready(Level::ReviewOnly)]);
    let mut gate = Gate::new(Level::ReviewOnly, checker);
    let mut notes = Vec::new();
    assert_eq!(
        poll_until(&mut gate, Instant::now(), true, &mut notes),
        Decision::Allow {
            review_notice: false
        }
    );
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn command_args_and_parse_result() {
    let overrides = Overrides {
        worker_url: Some("https://w.test".into()),
        channel: Some("o/r".into()),
        agent_id: Some("a1".into()),
        home: None,
    };
    assert_eq!(
        command_args(Tool::Codex, Path::new("/h"), &overrides),
        [
            "preflight",
            "--tool",
            "codex",
            "--home",
            "/h",
            "--worker-url",
            "https://w.test",
            "--channel",
            "o/r",
            "--agent-id",
            "a1",
        ]
    );
    assert_eq!(
        parse_result(Some(10), "disk: ok\nREADY review-only\n", ""),
        (Outcome::Ready(Level::ReviewOnly), None)
    );
    let (wait, note) = parse_result(Some(2), "", "bad config\n");
    assert_eq!(wait, Outcome::wait("preflight error (exit Some(2))", None));
    assert_eq!(
        note.as_deref(),
        Some("coor wrap: preflight stderr: bad config")
    );
}
