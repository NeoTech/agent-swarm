//! Tests of the delivery rules of `coor wrap` (deliver.rs, NeoTech/agent-swarm#446); rules from docs/decisions/446-coor-wrap.md.
use super::*;

const LONG: Duration = Duration::from_secs(600);
/// The broker time of each direct message.
const SENT: i64 = 1_797_084_300;

fn view(field: Field) -> View {
    View {
        field,
        quiet: LONG,
        keys_idle: LONG,
        clock: SENT,
    }
}

fn direct(line: &str) -> Action {
    Action::Direct {
        line: line.into(),
        sent: SENT,
    }
}

fn deliverer() -> Deliverer {
    Deliverer::new(Timings::default(), Some("NUDGE".into()))
}

fn ms(start: Instant, n: u64) -> Instant {
    start + Duration::from_millis(n)
}

#[test]
fn a_nudge_is_typed_into_an_idle_field_and_enter_follows_when_the_text_shows() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(Action::Nudge);
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("NUDGE".into()));
    // The text does not show yet, then shows before the settle time.
    assert_eq!(d.step(ms(t0, 50), view(Field::Empty)), Step::Wait);
    assert_eq!(d.step(ms(t0, 100), view(Field::Text)), Step::Wait);
    assert_eq!(d.step(ms(t0, 400), view(Field::Text)), Step::Enter);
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
    assert!(matches!(
        d.step(ms(t0, 6000), view(Field::Absent)),
        Step::GiveUp(_)
    ));
}

#[test]
fn no_enter_when_the_user_presses_a_key_after_the_text() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("D1"));
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("D1".into()));
    let key = View {
        keys_idle: Duration::from_millis(100),
        ..view(Field::Text)
    };
    assert!(matches!(d.step(ms(t0, 400), key), Step::GiveUp(_)));
}

#[test]
fn direct_messages_go_in_order_one_for_each_turn_and_before_the_nudge() {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(Action::Nudge);
    d.push(direct("D1"));
    d.push(direct("D2"));
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("D1".into()));
    assert_eq!(d.step(ms(t0, 400), view(Field::Text)), Step::Enter);
    // The gap after Enter: the next line waits.
    assert_eq!(d.step(ms(t0, 1000), view(Field::Empty)), Step::Wait);
    assert_eq!(
        d.step(ms(t0, 4000), view(Field::Empty)),
        Step::Type("D2".into())
    );
    assert_eq!(d.step(ms(t0, 4400), view(Field::Text)), Step::Enter);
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
    assert_eq!(d.step(ms(t0, 400), view(Field::Text)), Step::Enter);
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
        ..view(field)
    };
    let limit = classify::MAX_DIRECT_AGE_S;
    d.push(direct("D1"));
    d.push(direct("D2"));
    d.push(direct("D3"));
    // A dialog holds the lines. At the age limit the first one is typed.
    assert_eq!(d.step(t0, at(Field::Absent, 5)), Step::Wait);
    assert_eq!(d.step(t0, at(Field::Empty, limit)), Step::Type("D1".into()));
    assert_eq!(d.step(ms(t0, 400), at(Field::Text, limit)), Step::Enter);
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
    assert_eq!(d.step(ms(t0, 400), view(Field::Text)), Step::Enter);
    assert_eq!(
        d.step(ms(t0, 4000), view(Field::Empty)),
        Step::Type("D1".into())
    );
}
