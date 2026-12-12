//! Tests of the owed Enter of `coor wrap` after a stall of the host (deliver.rs, NeoTech/agent-swarm#476); rules from docs/decisions/476-wrap-late-enter.md.
use super::tests::{deliverer, direct, ms, view};
use super::*;

/// The field shows text, compared with the typed line as `typed`.
fn text(typed: Typed) -> View {
    View {
        typed,
        ..view(Field::Text)
    }
}

/// Type D1 and pass the give-up time with an empty field: the Enter is owed.
fn owed() -> (Deliverer, Instant) {
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("D1"));
    d.push(direct("D2"));
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("D1".into()));
    assert_eq!(d.typed_line(), Some("D1"));
    assert_eq!(d.step(ms(t0, 3000), view(Field::Empty)), Step::Wait);
    let stop = d.step(ms(t0, 5100), view(Field::Empty));
    assert_eq!(stop, Step::GiveUp(NOT_SHOWN.into()));
    (d, t0)
}

#[test]
fn the_typed_line_that_shows_after_8_s_gets_a_late_enter() {
    let (mut d, t0) = owed();
    // The field is empty: nothing new is typed on top of the owed line.
    assert_eq!(d.step(ms(t0, 6000), view(Field::Empty)), Step::Wait);
    // Only the start of the line shows: not yet a proof.
    assert_eq!(d.step(ms(t0, 7000), text(Typed::Start)), Step::Wait);
    let late = d.step(ms(t0, 8000), text(Typed::Line));
    assert_eq!(late, Step::LateEnter(Duration::from_secs(8)));
    assert_eq!(d.typed_line(), None);
    // The next line waits for the gap and an empty field, as after Enter.
    assert_eq!(d.step(ms(t0, 9000), view(Field::Empty)), Step::Wait);
    assert_eq!(
        d.step(ms(t0, 11_100), view(Field::Empty)),
        Step::Type("D2".into())
    );
}

#[test]
fn a_key_of_the_user_after_the_text_stops_the_late_enter() {
    let (mut d, t0) = owed();
    let key = View {
        keys_idle: Duration::from_secs(1),
        ..text(Typed::Line)
    };
    let lost = d.step(ms(t0, 8000), key);
    assert_eq!(lost, Step::Lost(KEY_AFTER_TEXT.into()));
    assert_eq!(d.typed_line(), None);
}

#[test]
fn other_text_in_the_field_stops_the_late_enter() {
    let (mut d, t0) = owed();
    let lost = d.step(ms(t0, 8000), text(Typed::Other));
    assert_eq!(lost, Step::Lost(OTHER_TEXT.into()));
    // The field has text: the next line waits for the user.
    assert_eq!(d.step(ms(t0, 20_000), text(Typed::Other)), Step::Wait);
}

/// An empty field, and the tool wrote output a short time ago.
fn written(field: Field) -> View {
    View {
        quiet: Duration::from_millis(200),
        ..view(field)
    }
}

#[test]
fn an_empty_field_past_the_bound_after_output_loses_the_line_and_typing_goes_on() {
    let (mut d, t0) = owed();
    for at in [10_000, 30_000, 60_000] {
        assert_eq!(
            d.step(ms(t0, at), written(Field::Empty)),
            Step::Wait,
            "{at}"
        );
    }
    // A dialog holds the owed line also past the bound.
    assert_eq!(d.step(ms(t0, 70_000), written(Field::Absent)), Step::Wait);
    let lost = d.step(ms(t0, 70_100), written(Field::Empty));
    let why = format!("{STILL_EMPTY} in 60 s: the line counts as lost");
    assert_eq!(lost, Step::Lost(why));
    // The next line goes when the tool is quiet again.
    assert_eq!(d.step(ms(t0, 70_200), written(Field::Empty)), Step::Wait);
    assert_eq!(
        d.step(ms(t0, 72_000), view(Field::Empty)),
        Step::Type("D2".into())
    );
}

#[test]
fn a_tool_that_wrote_nothing_since_the_text_keeps_the_enter_owed() {
    let (mut d, t0) = owed();
    // The tool wrote its last output before the text (quiet is long): the
    // screen model can be old. One log line, then no limit.
    let silent = d.step(ms(t0, 60_100), view(Field::Empty));
    assert_eq!(silent, Step::Note(SILENT_TOOL.into()));
    for at in [60_200, 120_000, 400_000] {
        assert_eq!(d.step(ms(t0, at), view(Field::Empty)), Step::Wait, "{at}");
    }
    // Output that is older than the text is no proof either.
    let old = View {
        quiet: Duration::from_secs(500),
        ..view(Field::Empty)
    };
    assert_eq!(d.step(ms(t0, 450_000), old), Step::Wait);
    // The tool answers at last and shows the line: the late Enter.
    // (The user pressed no key: the last key is older than the text.)
    let late = d.step(ms(t0, 450_100), text(Typed::Line));
    assert_eq!(late, Step::LateEnter(Duration::from_millis(450_100)));
}
