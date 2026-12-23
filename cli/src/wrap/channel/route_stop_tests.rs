//! Tests of a stop order and the older held tasks in the channel delivery of `coor wrap` (route.rs, NeoTech/agent-swarm#541): no held task is lost and none comes after a stop order that the tool got; rules from docs/decisions/541-wrap-preflight.md.
use super::*;
use crate::wrap::classify::tests::{command, me};

/// The hand-off of a held `GO` (1), the stop order (2) and a newer task (3),
/// as (seq, kind): while the gate holds the tasks, and after it opens.
fn handed(name: &str, order: Action, counts: [usize; 2]) -> [Vec<(u64, Kind)>; 2] {
    let now = jiff::Timestamp::now().as_second();
    let open = Arc::new(AtomicBool::new(false));
    let ready = Arc::clone(&open);
    let check = move || match ready.load(Ordering::SeqCst) {
        true => Outcome::Ready(Level::Full),
        false => Outcome::wait("usage", Some(1)),
    };
    let gate = Gate::new(Level::Full, Arc::new(check));
    let early = vec![event(direct("GO", now), "boss", 1)];
    let running = run_gated(name, Duration::from_secs(30), early, Some(gate));
    handoff::mark_ready(&running.dir, now).unwrap();
    running.feed.send(event(order, "boss", 2)).unwrap();
    let newer = event(direct("newer task", now), "boss", 3);
    running.feed.send(newer).unwrap();
    let seen = |count| {
        records(&running, count)
            .into_iter()
            .map(|record| (record.seq.unwrap(), record.kind))
            .collect::<Vec<_>>()
    };
    // The time for a line that must not come.
    std::thread::sleep(Duration::from_millis(500));
    let before = seen(counts[0]);
    open.store(true, Ordering::SeqCst);
    let after = seen(counts[1]);
    running.end();
    [before, after]
}

/// Review of PR 557: a typed `pause` for this agent or for a different one.
#[test]
fn a_typed_stop_order_never_loses_a_held_task() {
    for (name, args) in [("own", "alice"), ("other", "bob")] {
        let order = classify::classify(&command("all", "pause", &[args]), &me());
        assert_eq!(order, Action::Stop(Box::new(Action::Nudge)));
        let [before, after] = handed(&format!("route-{name}"), order, [1, 3]);
        assert_eq!(before, [(2, Kind::Nudge)], "{name}");
        let all = [(2, Kind::Nudge), (1, Kind::Nudge), (3, Kind::Direct)];
        assert_eq!(after, all, "{name}");
    }
}

#[test]
fn a_text_stop_order_never_loses_a_held_task_and_none_comes_after_it() {
    let now = jiff::Timestamp::now().as_second();
    let hold = Action::Stop(Box::new(direct("HOLD", now)));
    let [before, after] = handed("route-hold", hold, [1, 3]);
    assert_eq!(before, [(2, Kind::Direct)]);
    let all = [(2, Kind::Direct), (1, Kind::Nudge), (3, Kind::Direct)];
    assert_eq!(after, all);
}

/// `nudge = false`: there is no gate, so each direct message goes in the
/// order of its `seq`, as before #541. A typed command gives no event.
#[test]
fn with_the_nudges_off_each_direct_message_goes_in_its_order() {
    let now = jiff::Timestamp::now().as_second();
    let wait = Duration::from_secs(30);
    let options = Options { nudge: None, wait };
    let early = vec![event(direct("GO", now), "boss", 1)];
    let running = run_options("route-nudge-off", options, early, None);
    handoff::mark_ready(&running.dir, now).unwrap();
    let pause = classify::classify(&command("all", "pause", &["all"]), &me());
    let hold = Action::Stop(Box::new(direct("HOLD", now)));
    for (seq, action) in (2..).zip([pause, hold, direct("newer task", now)]) {
        running.feed.send(event(action, "boss", seq)).unwrap();
    }
    let seen: Vec<_> = records(&running, 3)
        .into_iter()
        .map(|record| (record.seq, record.kind))
        .collect();
    running.end();
    assert_eq!(seen, [1, 3, 4].map(|seq| (Some(seq), Kind::Direct)));
}
