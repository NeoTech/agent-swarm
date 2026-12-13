//! Tests of the check before Enter of `coor wrap`: the field holds the typed text alone (deliver.rs, NeoTech/agent-swarm#451, #453, #483); rules from docs/decisions/451-wrap-dim-field-text.md and 483-wrap-prompt-suggestion.md.
use super::*;

#[test]
fn no_enter_when_the_field_holds_more_than_the_typed_text() {
    // #451: text that was already in the field (for example dim text that
    // read as empty) shows with the typed line. Enter would submit both.
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("D1"));
    assert_eq!(d.step(t0, view(Field::Empty)), Step::Type("D1".into()));
    let other = "sometextalreadytypedD1";
    assert_eq!(d.step(ms(t0, 400), shows(other)), Step::Wait);
    assert_eq!(d.step(ms(t0, 4000), shows(other)), Step::Wait);
    assert_eq!(
        d.step(ms(t0, 6000), shows(other)),
        Step::GiveUp(OTHER_TEXT.into())
    );
    // The same during a turn, and for a part of the typed text.
    let (mut d, t0) = (typing_when_busy(), Instant::now());
    d.push(direct("D1 and more"));
    assert_eq!(
        d.step(t0, busy(Field::Empty)),
        Step::Type("D1 and more".into())
    );
    assert_eq!(d.step(ms(t0, 400), busy_shows("D1and")), Step::Wait);
    assert_eq!(d.step(ms(t0, 500), busy_shows("D1andmore")), Step::Enter);
}

#[test]
fn the_typed_text_is_compared_with_no_whitespace() {
    // The tool can wrap a long line at a space and indent the next row.
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("[coor direct · from boss] fix it"));
    assert!(matches!(d.step(t0, view(Field::Empty)), Step::Type(_)));
    let shown = screen::visible("[coor direct ·\n  from boss] fix   it");
    assert_eq!(d.step(ms(t0, 400), shows(&shown)), Step::Enter);
}

#[test]
fn no_enter_for_a_dim_draft_of_the_hint_form_next_to_the_typed_text() {
    // Review of PR #471: a dim draft of the user that matches the `Try "*"`
    // hint reads as an empty field, so coor types. The screen then shows the
    // draft and the typed line. The whole path (screen, read, step) must not
    // send Enter.
    let rule = "─".repeat(40);
    let read = |field: &str| {
        let mut parser = vt100::Parser::new(12, 60, 0);
        let bytes = format!("{rule}\r\n❯\u{a0}{field}\r\n{rule}\r\n");
        parser.process(bytes.as_bytes());
        let profile = screen::Profile::built_in("claude").unwrap();
        screen::read(parser.screen(), &profile)
    };
    fn at((field, text): &(Field, String)) -> View {
        View {
            text: text.clone(),
            ..view(*field)
        }
    }
    let draft = "\x1b[2mTry \"user draft\"\x1b[0m";
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("D1"));
    let empty = read(draft);
    assert_eq!(d.step(t0, at(&empty)), Step::Type("D1".into()));
    let both = read(&format!("{draft} D1"));
    assert_eq!(both.0, Field::Text);
    assert_eq!(d.step(ms(t0, 400), at(&both)), Step::Wait);
    let gave_up = Step::GiveUp(OTHER_TEXT.into());
    assert_eq!(d.step(ms(t0, 6000), at(&both)), gave_up);
}

#[test]
fn a_prompt_suggestion_is_typed_over_and_is_never_entered() {
    // #483: the whole path (screen, read, step) with the recorded prompt
    // suggestion of Claude Code 2.1.346.
    let rule = "─".repeat(40);
    let read = |field: &str| {
        let mut parser = vt100::Parser::new(12, 60, 0);
        let bytes = format!("{rule}\r\n\x1b[39m❯\u{a0}{field}\r\n{rule}\r\n");
        parser.process(bytes.as_bytes());
        let profile = screen::Profile::built_in("claude").unwrap();
        screen::read(parser.screen(), &profile)
    };
    let at = |(field, text): (Field, String)| View {
        text,
        ..view(field)
    };
    let suggestion = "\x1b[2myes, write the tests\x1b[0m";
    // The tool replaces the suggestion with the typed line: Enter.
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("D1"));
    assert_eq!(d.step(t0, at(read(suggestion))), Step::Type("D1".into()));
    assert_eq!(d.step(ms(t0, 400), at(read("D1"))), Step::Enter);
    // The suggestion stays next to the typed line: no Enter.
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("D1"));
    assert_eq!(d.step(t0, at(read(suggestion))), Step::Type("D1".into()));
    let both = read(&format!("D1 {suggestion}"));
    assert_eq!(d.step(ms(t0, 400), at(both.clone())), Step::Wait);
    let gave_up = Step::GiveUp(OTHER_TEXT.into());
    assert_eq!(d.step(ms(t0, 6000), at(both)), gave_up);
    // The suggestion stays alone (the typed text does not show): the field
    // reads empty, so no Enter; the Enter is owed and never goes on it.
    let (mut d, t0) = (deliverer(), Instant::now());
    d.push(direct("D1"));
    assert_eq!(d.step(t0, at(read(suggestion))), Step::Type("D1".into()));
    assert_eq!(d.step(ms(t0, 400), at(read(suggestion))), Step::Wait);
    let not_shown = Step::GiveUp(NOT_SHOWN.into());
    assert_eq!(d.step(ms(t0, 6000), at(read(suggestion))), not_shown);
    assert_eq!(d.step(ms(t0, 9000), at(read(suggestion))), Step::Wait);
}
