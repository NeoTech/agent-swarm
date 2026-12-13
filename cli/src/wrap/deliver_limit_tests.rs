//! Tests of the quiet limit of `coor wrap` (deliver.rs, NeoTech/agent-swarm#477): by default a nudge goes like a direct line; with `quiet_limit` it waits for a quiet tool only up to the limit; rules from docs/decisions/477-wrap-quiet-limit.md.
use super::*;

/// The broker time of each direct message.
const SENT: i64 = 1_797_084_300;

/// The tool writes now (a background subagent draws its timer), and the
/// field shows and is empty, as in an idle session.
fn busy() -> View {
    View {
        field: Field::Empty,
        text: String::new(),
        quiet: Duration::ZERO,
        keys_idle: Duration::from_secs(600),
        clock: SENT,
    }
}

/// The tool writes now, and the field shows this text.
fn busy_shows(text: &str) -> View {
    View {
        field: Field::Text,
        text: screen::visible(text),
        ..busy()
    }
}

fn secs(start: Instant, n: u64) -> Instant {
    start + Duration::from_secs(n)
}

/// `quiet_limit = 60`: the nudge waits for a quiet tool at most 60 s.
fn nudging() -> Deliverer {
    let timings = Timings {
        quiet_limit: Some(Duration::from_secs(60)),
        ..Timings::default()
    };
    Deliverer::new(timings, Some("NUDGE".into())).type_when_busy(true)
}

/// The default of `[wrap]` with a tool that takes input during a turn.
fn by_default() -> Deliverer {
    Deliverer::new(Timings::default(), Some("NUDGE".into())).type_when_busy(true)
}

#[test]
fn the_default_types_a_nudge_like_a_direct_message() {
    // The decision of #477: option 2, no wait for a quiet tool.
    assert_eq!(Timings::default().quiet_limit, Some(Duration::ZERO));
}

#[test]
fn by_default_a_nudge_goes_at_once_into_a_tool_that_never_stops_writing() {
    let (mut d, t0) = (by_default(), Instant::now());
    d.push(Action::Nudge);
    assert_eq!(d.step(t0, busy()), Step::Type("NUDGE".into()));
    let enter = t0 + Duration::from_millis(400);
    assert_eq!(d.step(enter, busy_shows("NUDGE")), Step::Enter);
    assert_eq!(d.waiting(), 0);
}

#[test]
fn by_default_a_nudge_keeps_the_rules_of_a_direct_message() {
    let (mut d, t0) = (by_default(), Instant::now());
    d.push(Action::Nudge);
    // A dialog, text of the user, or a key in the last 3 seconds.
    for field in [Field::Absent, Field::Text] {
        let view = View { field, ..busy() };
        assert_eq!(d.step(t0, view), Step::Wait);
    }
    let typing = View {
        keys_idle: Duration::from_secs(1),
        ..busy()
    };
    assert_eq!(d.step(t0, typing), Step::Wait);
    assert_eq!(d.step(t0, busy()), Step::Type("NUDGE".into()));
    assert_eq!(d.step(secs(t0, 1), busy_shows("NUDGE")), Step::Enter);
    // A gap between two nudges, also while the tool writes: 120 s after a
    // nudge into a busy tool (#486).
    d.push(Action::Nudge);
    assert_eq!(d.step(secs(t0, 60), busy()), Step::Wait);
    assert_eq!(d.step(secs(t0, 119), busy()), Step::Wait);
    assert_eq!(d.step(secs(t0, 120), busy()), Step::Type("NUDGE".into()));
}

#[test]
fn by_default_the_notice_of_an_ended_monitor_goes_at_once() {
    let (mut d, t0) = (by_default(), Instant::now());
    d.push(direct("D1"));
    d.notice("NOTICE".into());
    assert_eq!(d.step(t0, busy()), Step::Type("NOTICE".into()));
    assert_eq!(d.step(secs(t0, 1), busy_shows("NOTICE")), Step::Enter);
    assert_eq!(d.step(secs(t0, 4), busy()), Step::Type("D1".into()));
}

#[test]
fn by_default_a_tool_that_loses_input_during_a_turn_keeps_the_old_rule() {
    let (mut d, t0) = (
        Deliverer::new(Timings::default(), Some("NUDGE".into())).type_when_busy(false),
        Instant::now(),
    );
    d.push(Action::Nudge);
    assert_eq!(d.step(t0, busy()), Step::Wait);
    assert_eq!(d.step(secs(t0, 600), busy()), Step::Wait);
    let quiet = View {
        quiet: Duration::from_millis(1500),
        ..busy()
    };
    assert_eq!(d.step(secs(t0, 601), quiet), Step::Type("NUDGE".into()));
}

#[test]
fn a_nudge_goes_into_a_tool_that_never_stops_writing_after_the_limit() {
    let (mut d, t0) = (nudging(), Instant::now());
    d.push(Action::Nudge);
    for n in [0, 1, 30, 59] {
        assert_eq!(d.step(secs(t0, n), busy()), Step::Wait, "{n} s");
    }
    assert_eq!(d.step(secs(t0, 60), busy()), Step::Type("NUDGE".into()));
    // Enter follows by the normal rules, also while the tool writes.
    let enter = t0 + Duration::from_millis(60_400);
    assert_eq!(d.step(enter, busy_shows("NUDGE")), Step::Enter);
    assert_eq!(d.waiting(), 0);
}

#[test]
fn a_quiet_tool_gets_the_nudge_at_once_as_before() {
    let (mut d, t0) = (nudging(), Instant::now());
    d.push(Action::Nudge);
    let quiet = View {
        quiet: Duration::from_millis(1500),
        ..busy()
    };
    assert_eq!(d.step(t0, quiet), Step::Type("NUDGE".into()));
}

#[test]
fn no_limit_keeps_the_old_rule() {
    let timings = Timings {
        quiet_limit: None,
        ..Timings::default()
    };
    let (mut d, t0) = (
        Deliverer::new(timings, Some("NUDGE".into())),
        Instant::now(),
    );
    d.push(Action::Nudge);
    assert_eq!(d.step(t0, busy()), Step::Wait);
    assert_eq!(d.step(secs(t0, 86_400), busy()), Step::Wait);
    assert_eq!(d.waiting(), 1);
}

#[test]
fn after_the_limit_the_other_rules_still_hold() {
    let (mut d, t0) = (nudging(), Instant::now());
    d.push(Action::Nudge);
    assert_eq!(d.step(t0, busy()), Step::Wait);
    // A dialog, text of the user, or a key in the last 3 seconds.
    for field in [Field::Absent, Field::Text] {
        let view = View { field, ..busy() };
        assert_eq!(d.step(secs(t0, 90), view), Step::Wait);
    }
    let typing = View {
        keys_idle: Duration::from_secs(1),
        ..busy()
    };
    assert_eq!(d.step(secs(t0, 90), typing), Step::Wait);
    // The clock ran while the field was not free.
    assert_eq!(d.step(secs(t0, 91), busy()), Step::Type("NUDGE".into()));
}

#[test]
fn the_gap_between_nudges_still_holds_and_a_new_nudge_gets_a_new_clock() {
    let (mut d, t0) = (nudging(), Instant::now());
    d.push(Action::Nudge);
    assert_eq!(d.step(t0, busy()), Step::Wait);
    assert_eq!(d.step(secs(t0, 60), busy()), Step::Type("NUDGE".into()));
    assert_eq!(d.step(secs(t0, 61), busy_shows("NUDGE")), Step::Enter);
    // Nothing waits: the clock stops. The loop of pty.rs steps each 50 ms
    // or less, so the clock of the next nudge starts when it arrives.
    assert_eq!(d.step(secs(t0, 69), busy()), Step::Wait);
    d.push(Action::Nudge);
    assert_eq!(d.step(secs(t0, 70), busy()), Step::Wait);
    assert_eq!(d.step(secs(t0, 100), busy()), Step::Wait);
    // 60 s after the start of its wait. The first nudge went into a busy
    // tool, so the nudge gap is 120 s (#486): it ends at 180 s.
    assert_eq!(d.step(secs(t0, 130), busy()), Step::Wait);
    assert_eq!(d.step(secs(t0, 179), busy()), Step::Wait);
    assert_eq!(d.step(secs(t0, 180), busy()), Step::Type("NUDGE".into()));
}

#[test]
fn the_notice_of_an_ended_monitor_and_the_direct_lines_after_it_go_after_the_limit() {
    let (mut d, t0) = (nudging(), Instant::now());
    d.push(direct("D1"));
    d.notice("NOTICE".into());
    assert_eq!(d.step(t0, busy()), Step::Wait);
    assert_eq!(d.step(secs(t0, 59), busy()), Step::Wait);
    assert_eq!(d.step(secs(t0, 60), busy()), Step::Type("NOTICE".into()));
    assert_eq!(d.step(secs(t0, 61), busy_shows("NOTICE")), Step::Enter);
    assert_eq!(d.step(secs(t0, 64), busy()), Step::Type("D1".into()));
}

/// `when_busy = "hold"`, or a profile with `input_when_busy = false`: the
/// tool can lose input during a turn.
fn holding() -> Deliverer {
    Deliverer::new(Timings::default(), Some("NUDGE".into())).type_when_busy(false)
}

#[test]
fn a_held_direct_line_keeps_the_quiet_rule_with_no_limit() {
    let (mut d, t0) = (holding(), Instant::now());
    d.push(direct("D1"));
    d.push(Action::Nudge);
    assert_eq!(d.step(t0, busy()), Step::Wait);
    // The nudge stays behind the held line: the order of the log.
    assert_eq!(d.step(secs(t0, 600), busy()), Step::Wait);
    assert_eq!(d.waiting(), 2);
    let quiet = View {
        quiet: Duration::from_secs(2),
        ..busy()
    };
    assert_eq!(d.step(secs(t0, 601), quiet), Step::Type("D1".into()));
}

#[test]
fn a_tool_that_loses_input_during_a_turn_has_no_limit() {
    // The notice, a nudge, and the nudge of a held line that became old all
    // wait for a quiet tool: a line typed into a turn there is lost.
    let (mut d, t0) = (holding(), Instant::now());
    d.notice("NOTICE".into());
    d.push(direct("D1"));
    assert_eq!(d.step(t0, busy()), Step::Wait);
    assert_eq!(d.step(secs(t0, 600), busy()), Step::Wait);
    let quiet = View {
        quiet: Duration::from_secs(2),
        ..busy()
    };
    assert_eq!(
        d.step(secs(t0, 601), quiet.clone()),
        Step::Type("NOTICE".into())
    );
    assert_eq!(d.step(secs(t0, 602), busy_shows("NOTICE")), Step::Enter);
    let old = View {
        clock: SENT + classify::MAX_DIRECT_AGE_S + 1,
        ..busy()
    };
    assert_eq!(d.step(secs(t0, 700), old.clone()), Step::Wait);
    assert_eq!(d.waiting(), 1);
    let old_quiet = View {
        quiet: Duration::from_secs(2),
        ..old
    };
    assert_eq!(d.step(secs(t0, 701), old_quiet), Step::Type("NUDGE".into()));
}

#[test]
fn a_line_that_arrives_before_the_enter_of_the_last_line_gets_a_new_clock() {
    let (mut d, t0) = (nudging(), Instant::now());
    d.notice("NOTICE".into());
    assert_eq!(d.step(t0, busy()), Step::Wait);
    assert_eq!(d.step(secs(t0, 60), busy()), Step::Type("NOTICE".into()));
    // A nudge arrives while the notice waits for its Enter.
    d.push(Action::Nudge);
    let enter = t0 + Duration::from_millis(60_400);
    assert_eq!(d.step(enter, busy_shows("NOTICE")), Step::Enter);
    // Its clock starts at the next step, not at t0.
    let start = t0 + Duration::from_millis(60_450);
    assert_eq!(d.step(start, busy()), Step::Wait);
    assert_eq!(d.step(secs(t0, 120), busy()), Step::Wait);
    let limit = t0 + Duration::from_millis(120_450);
    assert_eq!(d.step(limit, busy()), Step::Type("NUDGE".into()));
}

fn direct(line: &str) -> Action {
    Action::Direct {
        line: line.into(),
        sent: SENT,
    }
}
