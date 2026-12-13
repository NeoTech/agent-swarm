//! Tests of the delivery rules of `coor wrap` (deliver.rs, NeoTech/agent-swarm#446, #451); rules from docs/decisions/446-coor-wrap.md.
use super::*;

pub(super) const LONG: Duration = Duration::from_secs(600);
/// The broker time of each direct message.
pub(super) const SENT: i64 = 1_797_084_300;

pub(super) fn view(field: Field) -> View {
    View {
        field,
        text: String::new(),
        quiet: LONG,
        keys_idle: LONG,
        clock: SENT,
    }
}

/// The field shows this text.
pub(super) fn shows(text: &str) -> View {
    View {
        text: screen::visible(text),
        ..view(Field::Text)
    }
}

pub(super) fn direct(line: &str) -> Action {
    Action::Direct {
        line: line.into(),
        sent: SENT,
    }
}

pub(super) fn deliverer() -> Deliverer {
    Deliverer::new(Timings::default(), Some("NUDGE".into()))
}

pub(super) fn ms(start: Instant, n: u64) -> Instant {
    start + Duration::from_millis(n)
}

#[test]
fn a_nudge_is_typed_into_an_idle_field_and_enter_follows_when_the_text_shows() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(Action::Nudge);
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("NUDGE".into()));
    // The text does not show yet, then shows before the settle time.
    assert_eq!(d.step(ms(t0, 50), view(Field::Empty)), Step::Wait);
    assert_eq!(d.step(ms(t0, 100), shows("NUDGE")), Step::Wait);
    assert_eq!(d.step(ms(t0, 400), shows("NUDGE")), Step::Enter);
    assert_eq!(d.waiting(), 0);
    assert_eq!(d.step(ms(t0, 9000), view(Field::Empty)), Step::Wait);
}

#[test]
fn nothing_is_typed_while_a_dialog_shows_or_the_user_has_text() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("D1"));
    for field in [Field::Absent, Field::Text] {
        assert_eq!(d.step(t0, view(field)), Step::Wait);
    }
    assert_eq!(d.waiting(), 1);
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("D1".into()));
}

#[test]
fn nothing_is_typed_while_the_tool_writes_or_the_user_types() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(Action::Nudge);
    let busy = View {
        quiet: Duration::from_millis(100),
        ..view(Field::Empty)
    };
    assert_eq!(d.step(t0, busy), Step::Wait);
    let typing = View {
        keys_idle: Duration::from_secs(1),
        ..view(Field::Empty)
    };
    assert_eq!(d.step(t0, typing), Step::Wait);
}

#[test]
fn no_enter_when_a_dialog_replaces_the_field_after_the_text() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("D1"));
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("D1".into()));
    assert_eq!(d.step(ms(t0, 1000), view(Field::Absent)), Step::Wait);
    assert_eq!(
        d.step(ms(t0, 6000), view(Field::Absent)),
        Step::GiveUp(NOT_SHOWN.into())
    );
}

#[test]
fn no_enter_when_the_user_presses_a_key_after_the_text() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("D1"));
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("D1".into()));
    let key = View {
        keys_idle: Duration::from_millis(100),
        ..shows("D1")
    };
    assert!(matches!(d.step(ms(t0, 400), key), Step::GiveUp(_)));
}

#[test]
fn no_enter_when_the_field_shows_a_different_text() {
    // #453: text of the tool, or a menu that looks like the field.
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("D1"));
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("D1".into()));
    for other in ["1. Yes", "D1 and more", "D", ""] {
        assert_eq!(d.step(ms(t0, 400), shows(other)), Step::Wait, "{other}");
    }
    assert_eq!(
        d.step(ms(t0, 6000), shows("1. Yes")),
        Step::GiveUp(OTHER_TEXT.into())
    );
    // The field still has text: nothing more is typed into it.
    d.push(direct("D2"));
    assert_eq!(d.step(ms(t0, 9000), shows("1. Yes")), Step::Wait);
}

#[test]
fn the_typed_line_gets_enter_also_when_it_wraps() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("run the tests and then stop"));
    let _ = d.step(t0, view(Field::Empty));
    // The rows of the field, the next one indented.
    let wrapped = shows("run the tests and\n  then stop");
    assert_eq!(d.step(ms(t0, 400), wrapped), Step::Enter);
}

#[test]
fn a_field_with_no_text_at_the_end_gives_the_old_reason() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("D1"));
    let _ = d.step(t0, view(Field::Empty));
    assert_eq!(
        d.step(ms(t0, 6000), view(Field::Empty)),
        Step::GiveUp(NOT_SHOWN.into())
    );
}

#[test]
fn a_failed_write_gives_no_enter_and_the_line_is_not_typed_again() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("D1"));
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("D1".into()));
    d.write_failed();
    // A part of the line can show: it gets no Enter, and the field has text.
    assert_eq!(d.step(ms(t0, 400), shows("D1")), Step::Wait);
    assert_eq!(d.waiting(), 0);
    d.push(direct("D2"));
    assert_eq!(
        d.step(ms(t0, 500), view(Field::Empty)),
        Step::Type("D2".into())
    );
}

#[test]
fn direct_messages_go_in_order_one_for_each_turn_and_before_the_nudge() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(Action::Nudge);
    d.push(direct("D1"));
    d.push(direct("D2"));
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("D1".into()));
    assert_eq!(d.step(ms(t0, 400), shows("D1")), Step::Enter);
    // The gap after Enter: the next line waits.
    assert_eq!(d.step(ms(t0, 1000), view(Field::Empty)), Step::Wait);
    assert_eq!(
        d.step(ms(t0, 4000), view(Field::Empty)),
        Step::Type("D2".into())
    );
    assert_eq!(d.step(ms(t0, 4400), shows("D2")), Step::Enter);
    assert_eq!(
        d.step(ms(t0, 8000), view(Field::Empty)),
        Step::Type("NUDGE".into())
    );
}

#[test]
fn nudges_join_and_keep_a_gap() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(Action::Nudge);
    d.push(Action::Nudge);
    assert_eq!(d.waiting(), 1);
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("NUDGE".into()));
    assert_eq!(d.step(ms(t0, 400), shows("NUDGE")), Step::Enter);
    d.push(Action::Nudge);
    assert_eq!(d.step(ms(t0, 30_000), view(Field::Empty)), Step::Wait);
    assert_eq!(
        d.step(ms(t0, 61_000), view(Field::Empty)),
        Step::Type("NUDGE".into())
    );
}

#[test]
fn nudges_off_types_only_direct_messages() {
    let (mut d, t0) = (Deliverer::new(Timings::default(), None), Instant::now());
    d.push(Action::Nudge);
    assert_eq!(d.waiting(), 0);
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Wait);
    d.push(direct("D1"));
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("D1".into()));
}

#[test]
fn too_many_waiting_direct_messages_become_a_nudge() {
    let mut d = deliverer();
    for n in 0..=MAX_WAITING {
        d.push(direct(&format!("D{n}")));
    }
    assert_eq!(d.waiting(), MAX_WAITING + 1);
    assert_eq!(
        d.step(Instant::now(), view(Field::Empty)),
        Step::Type("D1".into())
    );
}

#[test]
fn a_direct_message_that_became_old_while_it_waited_gives_the_nudge_only() {
    let (mut d, t0) = (deliverer(), Instant::now());
    let at = |field, age| View {
        clock: SENT + age,
        text: if field == Field::Text { "D1" } else { "" }.into(),
        ..view(field)
    };
    let limit = classify::MAX_DIRECT_AGE_S;
    d.push(direct("D1"));
    d.push(direct("D2"));
    d.push(direct("D3"));
    // A dialog holds the lines. At the age limit the first one is typed.
    assert_eq!(d.step(t0, at(Field::Absent, 5)), Step::Wait);
    assert_eq!(d.step(t0, at(Field::Empty, limit)), Step::Type("D1".into()));
    let typed = View {
        clock: SENT + limit,
        ..shows("D1")
    };
    assert_eq!(d.step(ms(t0, 400), typed), Step::Enter);
    // One second later the other lines are too old: one nudge for both.
    assert_eq!(
        d.step(ms(t0, 4000), at(Field::Empty, limit + 1)),
        Step::Type("NUDGE".into())
    );
    assert_eq!(d.waiting(), 0);
}

#[test]
fn a_notice_goes_before_the_waiting_lines_by_the_same_rules() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(Action::Nudge);
    d.push(direct("D1"));
    d.notice("NOTICE".into());
    assert_eq!(d.waiting(), 3);
    assert_eq!(d.step(t0, view(Field::Text)), Step::Wait);
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("NOTICE".into()));
    assert_eq!(d.step(ms(t0, 400), shows("NOTICE")), Step::Enter);
    assert_eq!(
        d.step(ms(t0, 4000), view(Field::Empty)),
        Step::Type("D1".into())
    );
}

/// The tool writes now: it works on a turn.
fn busy(field: Field) -> View {
    View {
        quiet: Duration::ZERO,
        ..view(field)
    }
}

/// The tool writes now, and the field shows this text.
fn busy_shows(text: &str) -> View {
    View {
        quiet: Duration::ZERO,
        ..shows(text)
    }
}

/// The rule of #464 with `quiet_limit = false`: the nudge and the notice
/// wait for a quiet tool. The default of #477 is in deliver_limit_tests.rs.
fn typing_when_busy() -> Deliverer {
    let timings = Timings {
        quiet_limit: None,
        ..Timings::default()
    };
    Deliverer::new(timings, Some("NUDGE".into())).type_when_busy(true)
}

#[test]
fn a_direct_line_is_typed_while_the_tool_writes_and_a_nudge_is_not() {
    let (mut d, t0) = (typing_when_busy(), Instant::now());
    d.push(Action::Nudge);
    d.push(direct("D1"));
    assert_eq!(d.step(t0, busy(Field::Empty)), Step::Type("D1".into()));
    assert_eq!(d.step(ms(t0, 400), busy_shows("D1")), Step::Enter);
    // The nudge waits for a quiet tool, also after the gap.
    assert_eq!(d.step(ms(t0, 9000), busy(Field::Empty)), Step::Wait);
    assert_eq!(d.waiting(), 1);
    assert_eq!(
        d.step(ms(t0, 9050), view(Field::Empty)),
        Step::Type("NUDGE".into())
    );
}

#[test]
fn hold_keeps_the_old_rule_for_a_direct_line() {
    // `when_busy = "hold"`, or a profile with `input_when_busy = false`.
    let (mut d, t0) = (deliverer().type_when_busy(false), Instant::now());
    d.push(direct("D1"));
    assert_eq!(d.step(t0, busy(Field::Empty)), Step::Wait);
    let almost = View {
        quiet: Duration::from_millis(1499),
        ..view(Field::Empty)
    };
    assert_eq!(d.step(t0, almost), Step::Wait);
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("D1".into()));
}

#[test]
fn a_busy_tool_still_needs_an_empty_field_and_idle_keys() {
    let (mut d, t0) = (typing_when_busy(), Instant::now());
    d.push(direct("D1"));
    for field in [Field::Absent, Field::Text] {
        assert_eq!(d.step(t0, busy(field)), Step::Wait);
    }
    let typing = View {
        keys_idle: Duration::from_secs(1),
        ..busy(Field::Empty)
    };
    assert_eq!(d.step(t0, typing), Step::Wait);
    assert_eq!(d.waiting(), 1);
}

#[test]
fn two_direct_lines_in_one_busy_turn_both_get_enter_in_order() {
    let (mut d, t0) = (typing_when_busy(), Instant::now());
    d.push(direct("D1"));
    d.push(direct("D2"));
    assert_eq!(d.step(t0, busy(Field::Empty)), Step::Type("D1".into()));
    assert_eq!(d.step(ms(t0, 100), busy_shows("D1")), Step::Wait);
    assert_eq!(d.step(ms(t0, 400), busy_shows("D1")), Step::Enter);
    // Claude Code queues the line and shows an empty field with a dim hint.
    assert_eq!(d.step(ms(t0, 1000), busy(Field::Empty)), Step::Wait);
    assert_eq!(
        d.step(ms(t0, 3400), busy(Field::Empty)),
        Step::Type("D2".into())
    );
    assert_eq!(d.step(ms(t0, 3800), busy_shows("D2")), Step::Enter);
    assert_eq!(d.waiting(), 0);
}

#[test]
fn a_key_of_the_user_stops_enter_also_during_a_turn() {
    let (mut d, t0) = (typing_when_busy(), Instant::now());
    d.push(direct("D1"));
    assert_eq!(d.step(t0, busy(Field::Empty)), Step::Type("D1".into()));
    let key = View {
        keys_idle: Duration::from_millis(100),
        ..busy_shows("D1")
    };
    assert_eq!(
        d.step(ms(t0, 400), key),
        Step::GiveUp(KEY_AFTER_TEXT.into())
    );
}

#[test]
fn a_direct_line_never_goes_before_the_notice_of_an_ended_monitor() {
    let (mut d, t0) = (typing_when_busy(), Instant::now());
    d.push(direct("D1"));
    d.notice("NOTICE".into());
    // During the turn both wait: the notice waits for a quiet tool.
    assert_eq!(d.step(t0, busy(Field::Empty)), Step::Wait);
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("NOTICE".into()));
    assert_eq!(d.step(ms(t0, 400), shows("NOTICE")), Step::Enter);
    assert_eq!(
        d.step(ms(t0, 4000), busy(Field::Empty)),
        Step::Type("D1".into())
    );
}

#[test]
fn an_old_direct_line_in_a_busy_turn_gives_a_nudge_that_waits() {
    let (mut d, t0) = (typing_when_busy(), Instant::now());
    d.push(direct("D1"));
    let old = |quiet| View {
        clock: SENT + classify::MAX_DIRECT_AGE_S + 1,
        quiet,
        ..view(Field::Empty)
    };
    assert_eq!(d.step(t0, old(Duration::ZERO)), Step::Wait);
    assert_eq!(d.step(t0, old(LONG)), Step::Type("NUDGE".into()));
}

#[path = "deliver_text_tests.rs"]
mod text;
