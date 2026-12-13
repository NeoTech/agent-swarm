//! Tests of the bounds of a nudge into a tool that writes to the screen in `coor wrap` (deliver.rs, pace.rs, NeoTech/agent-swarm#486): the gap doubles after such a nudge, and no nudge while a line waits in the queue of the tool; rules from docs/decisions/486-wrap-nudge-bounds.md.
use super::*;

const SENT: i64 = 1_797_084_300;
/// No key of the user for a long time.
const NO_KEYS: Duration = Duration::from_secs(100_000);

/// The tool wrote `ago_ms` ago (a background subagent draws its timer each
/// second), and the field shows and is empty.
fn wrote(ago_ms: u64) -> View {
    View {
        field: Field::Empty,
        text: String::new(),
        quiet: Duration::from_millis(ago_ms),
        keys_idle: NO_KEYS,
        clock: SENT,
    }
}

fn busy() -> View {
    wrote(0)
}

fn quiet() -> View {
    wrote(2000)
}

/// The field shows the queued-line hint of Claude Code as a dim hint.
fn queued() -> View {
    View {
        text: screen::visible(pace::QUEUED_HINT),
        ..busy()
    }
}

fn secs(start: Instant, n: u64) -> Instant {
    start + Duration::from_secs(n)
}

fn with_limit(limit: Option<Duration>) -> Deliverer {
    let timings = Timings {
        quiet_limit: limit,
        ..Timings::default()
    };
    Deliverer::new(timings, Some("NUDGE".into()))
        .type_when_busy(true)
        .queued_hint(Some(pace::QUEUED_HINT.into()))
}

/// The default of `[wrap]` (`quiet_limit = 0`) for the `claude` profile.
fn by_default() -> Deliverer {
    with_limit(Some(Duration::ZERO))
}

/// A new line arrives at `at`; the nudge is typed then and gets its Enter.
fn nudge(d: &mut Deliverer, at: Instant, view: View) {
    d.push(Action::Nudge);
    assert_eq!(d.step(at, view.clone()), Step::Type("NUDGE".into()));
    let shows = View {
        field: Field::Text,
        text: "NUDGE".into(),
        ..view
    };
    let enter = at + Duration::from_millis(400);
    assert_eq!(d.step(enter, shows), Step::Enter);
}

/// A new line arrives at `from`. The nudge waits until `at` and goes then.
fn nudge_waits(d: &mut Deliverer, from: Instant, at: Instant, view: View) {
    d.push(Action::Nudge);
    assert_eq!(d.step(from, view.clone()), Step::Wait);
    let before = at - Duration::from_secs(1);
    assert_eq!(d.step(before, view.clone()), Step::Wait);
    nudge(d, at, view);
}

#[test]
fn the_gap_doubles_after_each_nudge_into_a_busy_tool() {
    let (mut d, t0) = (by_default(), Instant::now());
    nudge(&mut d, t0, busy());
    let mut at = 0;
    for gap in [120, 240, 480, 600, 600] {
        nudge_waits(&mut d, secs(t0, at + 5), secs(t0, at + gap), busy());
        at += gap;
    }
}

#[test]
fn a_quiet_tool_gets_the_base_gap_and_ends_the_back_off() {
    let (mut d, t0) = (by_default(), Instant::now());
    nudge(&mut d, t0, busy());
    // Busy: 120 s. Quiet: 60 s, also right after a busy nudge.
    nudge_waits(&mut d, secs(t0, 5), secs(t0, 60), quiet());
    // The quiet nudge set the base gap: the next busy nudge after 60 s.
    nudge_waits(&mut d, secs(t0, 65), secs(t0, 120), busy());
}

#[test]
fn a_key_of_the_user_sets_the_base_gap() {
    let (mut d, t0) = (by_default(), Instant::now());
    nudge(&mut d, t0, busy());
    nudge_waits(&mut d, secs(t0, 5), secs(t0, 120), busy());
    // Gap 240 s now. The user pressed a key at 150 s.
    let key_at_150 = View {
        keys_idle: Duration::from_secs(30),
        ..busy()
    };
    nudge_waits(&mut d, secs(t0, 125), secs(t0, 180), key_at_150);
}

#[test]
fn with_a_limit_the_next_busy_nudge_waits_for_the_gap_and_the_limit() {
    // `quiet_limit = 300`: the limit is longer than the doubled gap.
    let (mut d, t0) = (with_limit(Some(Duration::from_secs(300))), Instant::now());
    nudge_waits(&mut d, t0, secs(t0, 300), busy());
    // The next line arrives at once: its clock and the gap of 120 s both
    // run; the limit is the longer one.
    nudge_waits(&mut d, secs(t0, 301), secs(t0, 601), busy());
    // `quiet_limit = 60`: the gap of 120 s is the longer one.
    let (mut d, t0) = (with_limit(Some(Duration::from_secs(60))), Instant::now());
    nudge_waits(&mut d, t0, secs(t0, 60), busy());
    nudge_waits(&mut d, secs(t0, 61), secs(t0, 180), busy());
}

#[test]
fn no_limit_gives_no_back_off() {
    // `quiet_limit = false`: each nudge goes into a quiet tool.
    let (mut d, t0) = (with_limit(None), Instant::now());
    nudge(&mut d, t0, quiet());
    for n in 1..4 {
        nudge_waits(&mut d, secs(t0, n * 60 - 30), secs(t0, n * 60), quiet());
    }
}

#[test]
fn no_nudge_while_a_line_waits_in_the_queue_of_the_tool() {
    let (mut d, t0) = (by_default(), Instant::now());
    d.push(Action::Nudge);
    assert_eq!(d.step(t0, queued()), Step::Wait);
    let quiet_queued = View {
        quiet: Duration::from_secs(5),
        ..queued()
    };
    assert_eq!(d.step(t0, quiet_queued), Step::Wait);
    // A direct line is not held by it.
    d.push(Action::Direct {
        line: "D1".into(),
        sent: SENT,
    });
    assert_eq!(d.step(t0, queued()), Step::Type("D1".into()));
    let shows = View {
        field: Field::Text,
        text: "D1".into(),
        ..busy()
    };
    assert_eq!(d.step(secs(t0, 1), shows), Step::Enter);
    // The notice of an ended monitor is not held either.
    d.notice("NOTICE".into());
    assert_eq!(d.step(secs(t0, 5), queued()), Step::Type("NOTICE".into()));
    let shows = View {
        field: Field::Text,
        text: "NOTICE".into(),
        ..busy()
    };
    assert_eq!(d.step(secs(t0, 6), shows), Step::Enter);
    assert_eq!(d.step(secs(t0, 10), queued()), Step::Wait);
    // The tool took the queued lines: the hint is gone.
    assert_eq!(d.step(secs(t0, 10), busy()), Step::Type("NUDGE".into()));
}

#[test]
fn a_profile_with_no_queued_hint_is_not_held() {
    let mut d = by_default().queued_hint(None);
    d.push(Action::Nudge);
    assert_eq!(d.step(Instant::now(), queued()), Step::Type("NUDGE".into()));
}
