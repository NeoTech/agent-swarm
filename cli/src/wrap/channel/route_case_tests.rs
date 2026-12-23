//! Tests of the gate in the channel delivery of `coor wrap` for the cases of NeoTech/agent-swarm#579: one check for nudges in a row, a check in flight at the change to the typed delivery, and a `GO` during a `WAIT`; rules from docs/decisions/579-wrap-preflight-cases.md.
use std::sync::atomic::AtomicUsize;

use super::*;
use crate::wrap::classify::tests::{command, me};
use crate::wrap::preflight::Task;

/// A gate that counts its checks. Each check takes `time`.
fn counting(time: Duration, check: impl Fn(usize) -> Outcome + Send + Sync + 'static) -> Counted {
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    let checker = move || {
        let n = seen.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(time);
        check(n)
    };
    (Gate::new(Level::Full, Arc::new(checker)), count)
}

type Counted = (Gate, Arc<AtomicUsize>);

/// Case 3: 20 nudges before one direct message ran 21 checks.
#[test]
fn nudges_in_a_row_need_one_check() {
    let now = jiff::Timestamp::now().as_second();
    let (gate, count) = counting(Duration::ZERO, |_| Outcome::Ready(Level::Full));
    let mut early: Vec<_> = (1..=20)
        .map(|seq| event(Action::Nudge, "eve", seq))
        .collect();
    early.push(event(direct("one", now), "boss", 21));
    early.push(event(Action::Nudge, "eve", 22));
    let limit = Duration::from_secs(30);
    let running = run_gated("route-nudges", limit, early, Some(gate));
    handoff::mark_ready(&running.dir, now).unwrap();
    let seen: Vec<_> = records(&running, 3)
        .into_iter()
        .map(|record| (record.seq.unwrap(), record.kind))
        .collect();
    let want = [(20, Kind::Nudge), (21, Kind::Direct), (22, Kind::Nudge)];
    assert_eq!(seen, want);
    assert_eq!(count.load(Ordering::SeqCst), 3);
    running.end();
}

/// Case 1: the channel stops during a check that then gives `WAIT`.
#[test]
fn the_typed_gate_gets_the_check_in_flight() {
    let now = jiff::Timestamp::now().as_second();
    // Only the first check gives WAIT: a second one would permit the task.
    let (gate, count) = counting(Duration::from_millis(1500), |n| match n {
        0 => Outcome::wait("usage: 96%", Some(600)),
        _ => Outcome::Ready(Level::Full),
    });
    let mut typed = gate.twin();
    let early = vec![event(direct("one", now), "boss", 1)];
    let limit = Duration::from_millis(200);
    let running = run_gated("route-in-flight", limit, early, Some(gate));
    handoff::mark_ready(&running.dir, now).unwrap();
    let start = Instant::now();
    while count.load(Ordering::SeqCst) == 0 {
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(5));
    }
    handoff::unmark_ready(&running.dir);
    running.typed.recv_timeout(Duration::from_secs(8)).unwrap();
    let mut notes = Vec::new();
    while notes.is_empty() {
        let task = Some(Task::Queued(0));
        let decision = typed.poll(Instant::now(), task, &mut |s| notes.push(s.to_string()));
        assert!(decision.hold, "the task must wait");
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(notes[0].contains("WAIT usage: 96%"), "{notes:?}");
    assert_eq!(count.load(Ordering::SeqCst), 1, "no second check");
    running.end();
}

/// A pause gives `retry=600`. The `resume` or the `GO` ends that time.
#[test]
fn a_go_or_a_resume_opens_the_gate_at_once() {
    let now = jiff::Timestamp::now().as_second();
    let resume = |to| classify::classify(&command(to, "resume", &["all"]), &me());
    let go = Action::Go(Box::new(direct("GO", now)));
    let all = Action::Go(Box::new(Action::Nothing));
    assert_eq!(resume("all"), all, "a resume to all has no event");
    for (name, order, last) in [
        ("all", all, None),
        ("group", resume("group:worker"), Some(Kind::Nudge)),
        ("direct", go, Some(Kind::Direct)),
    ] {
        let (gate, count) = counting(Duration::ZERO, |n| match n {
            0 => Outcome::wait("paused by operator", Some(600)),
            _ => Outcome::Ready(Level::Full),
        });
        let early = vec![event(direct("held", now), "boss", 1)];
        let limit = Duration::from_secs(30);
        let running = run_gated(&format!("route-go-{name}"), limit, early, Some(gate));
        handoff::mark_ready(&running.dir, now).unwrap();
        let start = Instant::now();
        while running.notes.lock().unwrap().len() < 2 {
            assert!(start.elapsed() < Duration::from_secs(8), "no WAIT: {name}");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(count.load(Ordering::SeqCst), 1);
        running.feed.send(event(order, "boss", 2)).unwrap();
        let want: Vec<_> = [Some(Kind::Direct), last].into_iter().flatten().collect();
        let seen: Vec<_> = records(&running, want.len())
            .into_iter()
            .map(|record| record.kind)
            .collect();
        assert_eq!(seen, want, "{name}");
        running.end();
    }
}

/// Case 1: an unread `full` line and a check in flight that gives
/// `review-only`. The tool must not get `full` after `review-only`.
#[test]
fn an_unread_level_line_goes_before_the_level_of_the_check_in_flight() {
    let now = jiff::Timestamp::now().as_second();
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    let checker = move || match seen.fetch_add(1, Ordering::SeqCst) {
        0 => Outcome::Ready(Level::Full),
        _ => {
            std::thread::sleep(Duration::from_millis(1500));
            Outcome::Ready(Level::ReviewOnly)
        }
    };
    let gate = Gate::new(Level::ReviewOnly, Arc::new(checker));
    let mut typed = gate.twin();
    let early = vec![
        event(direct("one", now), "boss", 1),
        event(direct("two", now), "boss", 2),
    ];
    let running = run_gated(
        "route-untold",
        Duration::from_millis(200),
        early,
        Some(gate),
    );
    handoff::mark_ready(&running.dir, now).unwrap();
    let start = Instant::now();
    while count.load(Ordering::SeqCst) < 2 {
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(5));
    }
    // No server read the `full` line.
    handoff::unmark_ready(&running.dir);
    let mut feeds = Vec::new();
    while feeds.len() < 2 {
        feeds.push(running.typed.recv_timeout(Duration::from_secs(8)).unwrap());
    }
    let level = |feed: &Feed| matches!(feed, Feed::Notice(text) if preflight::is_level(text));
    assert!(!feeds.iter().any(level), "{feeds:?}");
    let mut told = Vec::new();
    while told.len() < 2 {
        let task = Some(Task::Queued(0));
        let decision = typed.poll(Instant::now(), task, &mut |_| {});
        told.extend(decision.notice);
        assert!(start.elapsed() < Duration::from_secs(8), "{told:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
    let want = [preflight::FULL_NOTICE, preflight::REVIEW_ONLY_NOTICE];
    assert_eq!(told, want);
    running.end();
}
