//! Tests of a stop order in the typed delivery of `coor wrap` (deliver.rs, deliver_owed.rs, NeoTech/agent-swarm#541): it does not wait for the preflight gate, and no older held task comes after it; rules from docs/decisions/541-wrap-preflight.md.
use super::*;
use crate::wrap::classify::tests::stop_orders;

/// 2026-12-12T14:03:00Z, the time of the messages of the table.
const SENT: i64 = 1_797_084_180;

fn empty() -> View {
    View {
        field: Field::Empty,
        text: String::new(),
        quiet: Duration::from_secs(60),
        keys_idle: Duration::from_secs(100_000),
        clock: SENT,
    }
}

fn direct(line: &str) -> Action {
    Action::Direct {
        line: line.into(),
        sent: SENT,
    }
}

fn stop(action: Action) -> Action {
    Action::Stop(Box::new(action))
}

/// A deliverer whose tasks the gate holds.
fn held() -> Deliverer {
    held_with(true)
}

fn held_with(nudge: bool) -> Deliverer {
    let mut d = Deliverer::new(Timings::default(), nudge.then(|| "NUDGE".into()));
    d.set_hold_tasks(true);
    d
}

/// Each line that is typed in the 200 steps from `from` on, with its Enter.
fn typed(d: &mut Deliverer, from: Instant) -> Vec<String> {
    let mut lines = Vec::new();
    let mut at = from;
    for _ in 0..200 {
        at += Duration::from_secs(1);
        if let Step::Type(line) = d.step(at, empty()) {
            at += Duration::from_secs(1);
            let shows = View {
                field: Field::Text,
                text: screen::visible(&line),
                ..empty()
            };
            assert_eq!(d.step(at, shows), Step::Enter);
            lines.push(line);
        }
    }
    lines
}

#[test]
fn each_stop_order_is_typed_while_the_gate_holds_the_tasks() {
    for (name, action, text) in stop_orders() {
        let mut d = held();
        d.push(direct("held task"));
        d.push(action);
        let Step::Type(line) = d.step(Instant::now(), empty()) else {
            panic!("not typed: {name}");
        };
        assert_eq!(line.starts_with("[coor direct · from boss"), text, "{name}");
        assert_eq!(line == "NUDGE", !text, "{name}");
    }
}

/// Triage of PR 557: the gate held `GO`, `HOLD` was typed, and then `GO` came.
#[test]
fn a_held_go_is_not_typed_after_a_newer_hold() {
    let t0 = Instant::now();
    let later = t0 + Duration::from_secs(1000);
    let mut d = held();
    d.push(direct("GO"));
    d.push(stop(direct("HOLD")));
    d.push(direct("newer task"));
    assert_eq!(typed(&mut d, t0), ["HOLD"]);
    d.set_hold_tasks(false);
    // The nudge sends the agent to the log, which has `GO` before `HOLD`.
    assert_eq!(typed(&mut d, later), ["newer task", "NUDGE"]);

    // The same with a typed `pause`: its nudge covers the older task.
    let mut d = held();
    d.push(direct("GO"));
    d.push(stop(Action::Nudge));
    d.push(direct("newer task"));
    assert_eq!(typed(&mut d, t0), ["NUDGE"]);
    d.set_hold_tasks(false);
    assert_eq!(typed(&mut d, later), ["newer task"]);
}

/// With no hold (`preflight = false`), each message is typed in its order.
#[test]
fn with_no_hold_the_order_and_the_text_stay() {
    let mut d = held();
    d.set_hold_tasks(false);
    d.push(direct("GO"));
    d.push(stop(direct("HOLD")));
    d.push(direct("newer task"));
    d.push(stop(direct("STOP")));
    let all = ["GO", "HOLD", "newer task", "STOP"];
    assert_eq!(typed(&mut d, Instant::now()), all);
}

/// Review of PR 557: a stop order never loses an older held task, also when
/// it names a different agent, and the task never comes after a stop order
/// that the tool got. With the nudges off there is no nudge for the task.
#[test]
fn a_stop_order_never_loses_a_held_task() {
    let t0 = Instant::now();
    let later = t0 + Duration::from_secs(1000);
    for (name, action, text) in stop_orders() {
        for nudge in [true, false] {
            let mut d = held_with(nudge);
            d.push(direct("held task"));
            d.push(action.clone());
            d.push(direct("newer task"));
            let before = typed(&mut d, t0);
            d.set_hold_tasks(false);
            let after = typed(&mut d, later);
            let Action::Direct { line, .. } = action.clone().split().0 else {
                // A typed command: the fixed nudge, or no line.
                let want: [&[&str]; 2] = match nudge {
                    true => [&["NUDGE"], &["newer task"]],
                    false => [&[], &["held task", "newer task"]],
                };
                assert!(!text, "{name}");
                assert_eq!([before, after], want, "{name}, nudge {nudge}");
                continue;
            };
            let want: [&[&str]; 2] = match nudge {
                true => [&[&line], &["newer task", "NUDGE"]],
                false => [&["held task", &line], &["newer task"]],
            };
            assert_eq!([before, after], want, "{name}, nudge {nudge}");
        }
    }
}

/// A task that goes before the stop order uses no `READY`, and the `READY`
/// that was for it does not permit the next task.
#[test]
fn a_task_that_goes_with_a_stop_order_needs_no_check() {
    let now = Instant::now();
    let mut d = held_with(false);
    d.push(direct("held task"));
    let first = d.next_task(now, &empty());
    assert!(first.is_some());
    d.push(stop(direct("HOLD")));
    assert_eq!(d.next_task(now, &empty()), None);
    d.push(direct("newer task"));
    let next = d.next_task(now, &empty());
    assert!(next.is_some() && next != first, "{next:?}");
}
