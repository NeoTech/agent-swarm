//! Tests of a stop order and the older held tasks in the channel delivery of `coor wrap` (route.rs, NeoTech/agent-swarm#541): no held task is lost and none comes after a stop order that the tool got; rules from docs/decisions/541-wrap-preflight.md.
use super::*;
use crate::wrap::channel::handoff::tests::read_only;
use crate::wrap::classify::tests::{command, me};

/// The hand-off of a held `GO` (1), the stop order (2) and a newer task (3),
/// as (seq, kind): while the gate holds the tasks, and after it opens.
fn handed(name: &str, order: Action, nudge: bool, counts: [usize; 2]) -> [Vec<(u64, Kind)>; 2] {
    let now = jiff::Timestamp::now().as_second();
    let open = Arc::new(AtomicBool::new(false));
    let ready = Arc::clone(&open);
    let check = move || match ready.load(Ordering::SeqCst) {
        true => Outcome::Ready(Level::Full),
        false => Outcome::wait("usage", Some(1)),
    };
    let gate = Gate::new(Level::Full, Arc::new(check));
    let early = vec![event(direct("GO", now), "boss", 1)];
    let options = Options {
        nudge: nudge.then(|| "NUDGE".into()),
        wait: Duration::from_secs(30),
    };
    let running = run_options(name, options, early, Some(gate));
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

/// Review of PR 557: a typed `pause`, for this agent or for a different one,
/// made the held `GO` disappear with the nudges off.
#[test]
fn a_typed_stop_order_never_loses_a_held_task() {
    for (name, args) in [("own", "alice"), ("other", "bob")] {
        let order = || classify::classify(&command("all", "pause", &[args]), &me());
        assert_eq!(order(), Action::Stop(Box::new(Action::Nudge)));
        let [before, after] = handed(&format!("route-{name}-on"), order(), true, [1, 3]);
        assert_eq!(before, [(2, Kind::Nudge)], "{name}");
        let all = [(2, Kind::Nudge), (1, Kind::Nudge), (3, Kind::Direct)];
        assert_eq!(after, all, "{name}");
        // No line for the order: the held messages do not change.
        let [before, after] = handed(&format!("route-{name}-off"), order(), false, [0, 2]);
        assert_eq!(before, [], "{name}");
        assert_eq!(after, [(1, Kind::Direct), (3, Kind::Direct)], "{name}");
    }
}

#[test]
fn a_text_stop_order_never_loses_a_held_task_and_none_comes_after_it() {
    let now = jiff::Timestamp::now().as_second();
    let hold = || Action::Stop(Box::new(direct("HOLD", now)));
    let [before, after] = handed("route-hold-on", hold(), true, [1, 3]);
    assert_eq!(before, [(2, Kind::Direct)]);
    let all = [(2, Kind::Direct), (1, Kind::Nudge), (3, Kind::Direct)];
    assert_eq!(after, all);
    // With the nudges off, the held task goes first and the stop order last.
    let [before, after] = handed("route-hold-off", hold(), false, [2, 3]);
    assert_eq!(before, [(1, Kind::Direct), (2, Kind::Direct)]);
    assert_eq!(after[2..], [(3, Kind::Direct)]);
}

/// The hand-off fails while a held task goes before the stop order: the
/// typed delivery gets each line, in the same order.
#[test]
fn a_failed_hand_off_loses_no_line_of_a_stop_order() {
    let now = jiff::Timestamp::now().as_second();
    let dir = temp("route-hold-fail");
    let (out, typed) = mpsc::channel();
    let wait = || Outcome::wait("usage", Some(600));
    let mut router = Router {
        writer: read_only(&dir),
        options: Options {
            nudge: None,
            wait: Duration::from_secs(30),
        },
        unread: VecDeque::new(),
        pending_tasks: VecDeque::new(),
        handed: 0,
        gate: Some(Gate::new(Level::Full, Arc::new(wait))),
        state: State::Live,
        monitor_ended: None,
        out,
        note: Box::new(|_| {}),
    };
    let hold = Action::Stop(Box::new(direct("HOLD", now)));
    let all = [direct("GO", now), direct("task", now), hold];
    for (seq, action) in (1..).zip(&all) {
        router.take(event(action.clone(), "boss", seq));
    }
    let seen: Vec<_> = typed
        .try_iter()
        .map(|feed| match feed {
            Feed::Action(action) | Feed::Event(action, _) => action,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(seen, all);
    assert!(router.end().typed);
    let _ = std::fs::remove_dir_all(&dir);
}
