//! Tests of the prompt suggestion in the input field of `coor wrap` (screen.rs, NeoTech/agent-swarm#483); the screen is from Claude Code 2.1.346 in tmux (`capture-pane -e`), recorded on 2026-12-13, ECMA-48.
use super::*;

fn claude() -> Profile {
    Profile::built_in("claude").unwrap()
}

/// The claude profile without the switch: the rule of #451 alone.
fn no_suggestion() -> Profile {
    Profile {
        dim_is_suggestion: false,
        ..claude()
    }
}

fn read_text(bytes: &str, profile: &Profile) -> (Field, String) {
    let mut parser = vt100::Parser::new(23, 80, 0);
    parser.process(bytes.as_bytes());
    read(parser.screen(), profile)
}

/// The lower rows of an idle Claude Code session after a turn, as recorded:
/// the upper frame line has the session name, the field has the prompt, a
/// no-break space and the suggestion in dim (SGR 2) with the default
/// colour. The cursor is at column 2, at the start of the suggestion.
fn idle(field: &str) -> String {
    let rule = "─".repeat(60);
    let named = format!("\x1b[38;5;244m{rule} agent-swarm-debug ─\x1b[39m");
    let closing = format!("\x1b[38;5;244m{}\x1b[39m", "─".repeat(80));
    format!(
        "  Do you want me to write tests for it?\r\n\r\n\
         \x1b[38;5;246m✻ Crunched for 4s · done 12:13 AM\x1b[39m\r\n\r\n\
         {named}\r\n{field}\r\n{closing}\r\n\
         \x1b[38;5;211m  ⏵⏵ bypass permissions on\x1b[38;5;246m (shift+tab to cycle)\x1b[39m"
    )
}

const SUGGESTION: &str = "\x1b[39m❯\u{a0}\x1b[2myes, write the tests\x1b[0m";

#[test]
fn a_suggestion_alone_is_an_empty_field_for_typing() {
    // The defect of #483: with the rule of #451 alone, the suggestion was
    // text, and coor typed nothing while it showed.
    let screen = idle(SUGGESTION);
    assert_eq!(read_text(&screen, &claude()), (Field::Empty, String::new()));
    assert_eq!(
        read_text(&screen, &no_suggestion()),
        (Field::Text, "yes,writethetests".into())
    );
    // A suggestion that is also in the form of a hint is empty too.
    let hint_form = "\x1b[39m❯\u{a0}\x1b[2mTry \"fix lint errors\"\x1b[0m";
    assert_eq!(read_text(&idle(hint_form), &claude()).0, Field::Empty);
}

#[test]
fn text_that_is_not_dim_is_text() {
    // A typed character replaces the suggestion (recorded): the field then
    // has normal text only, and each line of coor waits.
    let typed = "\x1b[39m❯\u{a0}x";
    assert_eq!(
        read_text(&idle(typed), &claude()),
        (Field::Text, "x".into())
    );
    // Right or Tab takes the suggestion as normal text (recorded).
    let taken = "\x1b[39m❯\u{a0}yes, write the tests";
    let field = read_text(&idle(taken), &claude());
    assert_eq!(field, (Field::Text, "yes,writethetests".into()));
}

#[test]
fn dim_text_next_to_normal_text_is_text_and_in_the_field_text() {
    // A tool that keeps the suggestion after the typed line: the state is
    // text, and the field text has both, so the compare says Other.
    let both = "\x1b[39m❯\u{a0}[coor nudge] hi \x1b[2myes, write the tests\x1b[0m";
    let (field, text) = read_text(&idle(both), &claude());
    assert_eq!(field, Field::Text);
    assert_eq!(text, "[coornudge]hiyes,writethetests");
    assert_eq!(
        compare(&text, &visible("[coor nudge] hi"), None),
        Typed::Other
    );
    // Dim text before the typed line (dim text of the user in a different
    // tool, #451): the same, no Enter.
    let before = "\x1b[39m❯\u{a0}\x1b[2mold \x1b[0m[coor nudge] hi";
    let (field, text) = read_text(&idle(before), &claude());
    assert_eq!(field, Field::Text);
    assert_eq!(
        compare(&text, &visible("[coor nudge] hi"), None),
        Typed::Other
    );
}

#[test]
fn a_suggestion_on_more_rows_is_not_the_field_of_one_line() {
    // Only a field of one row is empty: a suggestion that wraps onto a
    // second row keeps the lines waiting (fails closed, not seen live).
    let wrapped = "\x1b[39m❯\u{a0}\x1b[2mone two\r\n  three\x1b[0m";
    assert_eq!(read_text(&idle(wrapped), &claude()).0, Field::Absent);
}
