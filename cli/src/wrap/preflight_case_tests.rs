//! Tests of the preflight gate of `coor wrap` for the cases of NeoTech/agent-swarm#579: a check in flight at the change to the typed delivery, the age of a `READY`, and a `GO` or a `resume` during a `WAIT`; rules from docs/decisions/579-wrap-preflight-cases.md.
use std::cell::RefCell;
use std::sync::mpsc::{channel, Sender};

use super::*;

const DIRECT: Option<Task> = Some(Task::Queued(0));

/// A checker whose checks wait for a result of the test.
fn held_checker() -> (Checker, Sender<Outcome>) {
    let (tx, rx) = channel();
    let rx = Mutex::new(rx);
    (Arc::new(move || rx.lock().unwrap().recv().unwrap()), tx)
}

fn is_checking(gate: &Gate) -> bool {
    matches!(gate.state, GateState::Checking(..))
}

/// Case 1: the result of a check in flight counts after the change.
#[test]
fn a_wait_in_flight_counts_for_the_typed_delivery() {
    let (checker, results) = held_checker();
    let mut channel = Gate::new(Level::Full, checker);
    let mut typed = channel.twin();
    let (mut notes, t0) = (Vec::new(), Instant::now());
    let mut quiet = |_: &str| {};
    assert_eq!(channel.poll(t0, DIRECT, &mut quiet), HOLD);
    // The idle typed gate leaves the check of a live channel alone.
    assert_eq!(typed.poll(t0, None, &mut quiet), HOLD);
    assert!(is_checking(&channel) && !is_checking(&typed));
    channel.hand_over(None);
    assert_eq!(typed.poll(t0, DIRECT, &mut quiet), HOLD);
    // One result only: a second check would get this one, and permit the task.
    results
        .send(Outcome::wait("usage: 96%", Some(300)))
        .unwrap();
    assert_eq!(poll_until(&mut typed, t0, DIRECT, &mut notes), HOLD);
    assert_eq!(typed.shared().until, Some(t0 + secs(300)));
    assert_eq!(notes.len(), 1, "{notes:?}");
}

/// A `READY` of the channel gives its level, and the task gets its own check.
#[test]
fn a_ready_in_flight_tells_the_level_and_permits_no_other_task() {
    let (checker, results) = held_checker();
    let mut channel = Gate::new(Level::Full, checker);
    let mut typed = channel.twin();
    let t0 = Instant::now();
    channel.poll(t0, DIRECT, &mut |_| {});
    channel.hand_over(None);
    results.send(REVIEW).unwrap();
    let decision = loop {
        let decision = typed.poll(t0, DIRECT, &mut |_| {});
        if decision != HOLD {
            break decision;
        }
        assert!(t0.elapsed() < secs(10));
        std::thread::sleep(Duration::from_millis(2));
    };
    assert!(decision.hold);
    assert_eq!(decision.notice, Some(REVIEW_ONLY_NOTICE));
    assert!(is_checking(&typed), "the task has its own check");
    results.send(REVIEW).unwrap();
    assert_eq!(poll_until(&mut typed, t0, DIRECT, &mut Vec::new()), ALLOW);
}

/// Case 2: the channel was away for 75 s, and the check ended at its start.
#[test]
fn the_age_of_a_ready_starts_when_its_check_ends() {
    let wait = Outcome::wait("usage: 96%", Some(5));
    let mut gate = Gate::new(Level::Full, seq_checker(vec![FULL, wait]));
    let t0 = Instant::now();
    assert_eq!(gate.poll(t0, DIRECT, &mut |_| {}), HOLD);
    let late = poll_until(&mut gate, t0 + secs(75), DIRECT, &mut Vec::new());
    assert_eq!(late, HOLD, "a READY of 75 s ago needs a new check");
}

/// A `READY full` that is too old tells no level: the next check gives a
/// `WAIT`, and the tool must not hear that it can take new issues.
#[test]
fn a_ready_that_is_too_old_tells_no_level() {
    let wait = Outcome::wait("usage: 96%", Some(5));
    let mut gate = Gate::new(Level::ReviewOnly, seq_checker(vec![FULL, wait]));
    let t0 = Instant::now();
    assert_eq!(gate.poll(t0, DIRECT, &mut |_| {}), HOLD);
    let mut notices = Vec::new();
    for _ in 0..1000 {
        let decision = gate.poll(t0 + secs(75), DIRECT, &mut |_| {});
        notices.extend(decision.notice);
        assert!(decision.hold);
        if gate.shared().until.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(gate.shared().until, Some(t0 + secs(80)));
    assert_eq!(notices, Vec::<&str>::new());
    assert!(gate.shared().told_review, "the level stays review-only");
}

/// After a `resume`, the next check decides, not the retry time of the pause.
#[test]
fn a_go_ends_the_retry_time() {
    let paused = || Outcome::wait("paused by operator", Some(600));
    let mut gate = Gate::new(Level::Full, seq_checker(vec![paused(), FULL]));
    let (mut notes, t0) = (Vec::new(), Instant::now());
    assert_eq!(poll_until(&mut gate, t0, DIRECT, &mut notes), HOLD);
    assert_eq!(gate.shared().until, Some(t0 + secs(600)));
    gate.check_again();
    let after = poll_until(&mut gate, t0 + secs(1), DIRECT, &mut notes);
    assert_eq!(after, ALLOW);

    // A check that began before the `GO`: its WAIT is old. The next WAIT counts.
    let (checker, results) = held_checker();
    let mut gate = Gate::new(Level::Full, checker);
    gate.poll(t0, DIRECT, &mut |_| {});
    gate.check_again();
    results.send(paused()).unwrap();
    results.send(paused()).unwrap();
    assert_eq!(poll_until(&mut gate, t0, DIRECT, &mut notes), HOLD);
    assert_eq!(gate.shared().until, Some(t0 + secs(600)));
    assert_eq!(notes.len(), 3, "{notes:?}");
}

/// The typed delivery passes each `GO` and `resume` to the gate, also a
/// `resume` that types nothing.
#[test]
fn the_typed_delivery_gives_a_go_to_the_gate() {
    let line = "[coor direct · from boss · seq 3 · t] GO".to_string();
    let go = Action::Direct { line, sent: 1_000 };
    for order in [go, Action::Nudge, Action::Nothing] {
        let paused = Outcome::wait("paused by operator", Some(600));
        let mut gate = Gate::new(Level::Full, seq_checker(vec![paused, FULL]));
        let mut deliverer = Deliverer::new(Timings::default(), Some("NUDGE".into()));
        let t0 = Instant::now();
        assert_eq!(poll_until(&mut gate, t0, DIRECT, &mut Vec::new()), HOLD);
        deliverer.push(Action::Go(Box::new(order.clone())));
        gate_pty(
            Some(&mut gate),
            &mut deliverer,
            t0,
            &view(1_000),
            &mut |_| {},
        );
        assert_eq!(gate.shared().until, None, "{order:?}");
        assert!(!deliverer.take_go(), "one time only");
    }
}

thread_local! {
    /// The test seam of `Gate::shared`: runs before each lock of this thread.
    static BEFORE_LOCK: RefCell<Option<Box<dyn FnMut()>>> = const { RefCell::new(None) };
}

/// Run the hook of this thread. A lock inside the hook runs no hook.
pub(in super::super) fn before_lock() {
    let Some(mut hook) = BEFORE_LOCK.with(|slot| slot.borrow_mut().take()) else {
        return;
    };
    hook();
    BEFORE_LOCK.with(|slot| *slot.borrow_mut() = Some(hook));
}

/// The channel ends between two locks of a typed poll: its unread `full`
/// line must not come after the `review-only` of its ended check (#579).
#[test]
fn a_hand_over_between_two_locks_of_a_poll_gives_no_old_level() {
    for at_lock in 1..=4 {
        let mut channel = Gate::new(Level::ReviewOnly, seq_checker(vec![FULL]));
        let t0 = Instant::now();
        let told = poll_until(&mut channel, t0, DIRECT, &mut Vec::new());
        assert_eq!(told, allow(FULL_NOTICE));
        channel.state = GateState::Checking(Running::ended(REVIEW, DIRECT, t0));
        let mut typed = channel.twin();
        let mut locks = 0;
        let hook: Box<dyn FnMut()> = Box::new(move || {
            locks += 1;
            if locks == at_lock {
                channel.hand_over(Some(FULL_NOTICE));
            }
        });
        BEFORE_LOCK.with(|slot| *slot.borrow_mut() = Some(hook));
        let mut notices = Vec::new();
        for _ in 0..3 {
            notices.extend(typed.poll(t0, None, &mut |_| {}).notice);
        }
        BEFORE_LOCK.with(|slot| slot.borrow_mut().take());
        assert_eq!(
            notices.last(),
            Some(&REVIEW_ONLY_NOTICE),
            "{at_lock}: {notices:?}"
        );
        assert!(typed.shared().told_review, "{at_lock}");
    }
}
