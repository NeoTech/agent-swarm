//! Tests of the input field state in `coor wrap` (screen.rs, NeoTech/agent-swarm#446, #464, #451, #453); screens of Claude Code 2.1.346, ECMA-48.
use super::*;

fn claude() -> Profile {
    Profile::built_in("claude").unwrap()
}

fn look(bytes: &str, profile: &Profile) -> Field {
    let mut parser = vt100::Parser::new(12, 60, 0);
    parser.process(bytes.as_bytes());
    field(parser.screen(), profile)
}

const RULE: &str = "\x1b[38;5;244m────────────────────────────────────────\x1b[39m";

/// The lower lines of an idle Claude Code screen: the hint text is dim.
fn idle() -> String {
    format!("banner\r\n{RULE}\r\n❯\u{a0}\x1b[2mTry \"fix lint errors\"\x1b[0m\r\n{RULE}\r\n  auto mode on")
}

#[test]
fn the_idle_field_with_the_dim_hint_is_empty() {
    assert_eq!(look(&idle(), &claude()), Field::Empty);
}

/// The lower lines of Claude Code 2.1.346 during a turn, recorded on
/// 2026-12-12 (#464): a queued line in the transcript, the spinner, the
/// upper frame line with the session name and the field.
fn turn(field: &str) -> String {
    let named = "\x1b[38;5;244m──────────────────────── session ─\x1b[39m";
    format!(
        "\x1b[38;5;246m\x1b[48;5;237m❯ Say the word PELICAN.\x1b[39m\r\n\
         \x1b[38;5;246m\x1b[49m  ⎿  Queued · ctrl+x ctrl+s to send now\x1b[39m\r\n\r\n\
         \x1b[38;5;174m*\x1b[39m Honking… (17s)\r\n\r\n\
         {named}\r\n{field}\r\n{RULE}\r\n  auto mode on · esc to interrupt"
    )
}

#[test]
fn the_field_during_a_turn_is_read_as_when_idle() {
    // Empty during the turn, and empty with the dim hint after a line was
    // queued: the queued line above is not the field.
    let empty = "\x1b[38;5;246m❯\u{a0}\x1b[39m";
    let hint = "\x1b[38;5;246m❯\u{a0}\x1b[2m\x1b[39mPress up to edit queued messages\x1b[0m";
    assert_eq!(look(&turn(empty), &claude()), Field::Empty);
    assert_eq!(look(&turn(hint), &claude()), Field::Empty);
    // The typed line before Enter is text.
    let typed = "❯\u{a0}Say the word WALRUS.";
    assert_eq!(look(&turn(typed), &claude()), Field::Text);
}

#[test]
fn text_of_the_user_in_the_field() {
    let screen = format!("{RULE}\r\n❯\u{a0}abc\r\n{RULE}\r\n");
    assert_eq!(look(&screen, &claude()), Field::Text);
}

#[test]
fn a_dialog_with_the_same_glyph_is_not_the_field() {
    let screen = format!(
        "{RULE}\r\n Accessing workspace:\r\n\r\n ❯ No, exit\r\n   Yes, I trust this folder\r\n\r\n enter to confirm"
    );
    assert_eq!(look(&screen, &claude()), Field::Absent);
    let menu = "Do you want to proceed?\r\n❯ 1. Yes\r\n  2. No\r\n";
    assert_eq!(look(menu, &claude()), Field::Absent);
}

/// An empty framed field that shows with a dialog on the same screen (#449).
fn stale_field() -> String {
    format!("{RULE}\r\n❯\u{a0}\r\n{RULE}\r\n")
}

#[test]
fn a_permission_dialog_above_an_empty_framed_field_is_absent() {
    let screen = format!(
        "Do you want to proceed?\r\n❯ 1. Yes\r\n  2. No\r\n{}",
        stale_field()
    );
    assert_eq!(look(&screen, &claude()), Field::Absent);
    let below = format!(
        "{}Bash command\r\n ❯ 1. Yes\r\n   2. No, and tell Claude\r\n",
        stale_field()
    );
    assert_eq!(look(&below, &claude()), Field::Absent);
}

#[test]
fn each_claude_dialog_text_blocks_an_empty_framed_field() {
    for text in CLAUDE_DIALOG {
        let screen = format!("{text}\r\n{}", stale_field());
        assert_eq!(look(&screen, &claude()), Field::Absent, "{text}");
    }
    let trust = format!(
        " Accessing workspace:\r\n ❯ No, exit\r\n   Yes\r\n enter to confirm\r\n{}",
        stale_field()
    );
    assert_eq!(look(&trust, &claude()), Field::Absent);
}

#[test]
fn a_selected_menu_option_with_no_dialog_text_blocks_the_field() {
    let screen = format!("Select model\r\n❯\u{a0}2.\u{a0}Opus\r\n{}", stale_field());
    assert_eq!(look(&screen, &claude()), Field::Absent);
}

#[test]
fn the_menu_cursor_is_a_glyph_and_a_numbered_option() {
    for line in ["❯ 1. Yes", "  ❯ 12. x", "❯\u{a0}3.", "❯1."] {
        assert!(menu_cursor(line, "❯"), "{line}");
    }
    for line in ["❯ Yes", "❯ 1 Yes", "❯ ", "1. Yes", "x ❯ 1. Yes", "❯ .1"] {
        assert!(!menu_cursor(line, "❯"), "{line}");
    }
}

#[test]
fn text_of_the_user_that_starts_with_a_number_is_text() {
    let screen = format!("{RULE}\r\n❯\u{a0}1. fix the lint\r\n{RULE}\r\n");
    assert_eq!(look(&screen, &claude()), Field::Text);
}

#[test]
fn a_dialog_text_in_the_field_is_text_and_outside_it_is_a_dialog() {
    for text in CLAUDE_DIALOG {
        let typed = format!("❯\u{a0}[coor direct] {text} rebase?");
        assert_eq!(look(&turn(&typed), &claude()), Field::Text, "{text}");
        // The text on a second row of a line that wraps.
        let wrapped = format!("❯\u{a0}[coor direct] first\r\n  {text} rebase?");
        assert_eq!(look(&turn(&wrapped), &claude()), Field::Text, "{text}");
        // A dialog that opens after the line was typed: no Enter.
        let opened = format!("{text}\r\n{RULE}\r\n{typed}\r\n{RULE}\r\n");
        assert_eq!(look(&opened, &claude()), Field::Absent, "{text}");
    }
}

#[test]
fn an_input_of_two_lines_is_not_typed_into() {
    // Text, not Empty: coor types nothing into it, and the text of a
    // delivery that shows on two rows gets its Enter.
    let screen = format!("{RULE}\r\n❯\u{a0}one\r\n  two\r\n{RULE}\r\n");
    assert_eq!(look(&screen, &claude()), Field::Text);
}

#[test]
fn a_long_line_that_wraps_inside_the_frame_is_text() {
    let long = "x".repeat(130);
    let screen = format!("banner\r\n{RULE}\r\n❯\u{a0}{long}\r\n{RULE}\r\n  auto mode on");
    assert_eq!(look(&screen, &claude()), Field::Text);
}

#[test]
fn text_only_on_a_lower_row_of_the_field_is_text() {
    let screen = format!("{RULE}\r\n❯\u{a0}\r\n  tail\r\n{RULE}\r\n");
    assert_eq!(look(&screen, &claude()), Field::Text);
}

#[test]
fn a_field_of_several_empty_rows_is_not_empty() {
    let screen = format!("{RULE}\r\n❯\u{a0}\r\n\r\n{RULE}\r\n");
    assert_eq!(look(&screen, &claude()), Field::Absent);
}

#[test]
fn a_field_with_no_closing_frame_is_absent() {
    let long = "x".repeat(130);
    assert_eq!(
        look(&format!("{RULE}\r\n❯\u{a0}{long}\r\n"), &claude()),
        Field::Absent
    );
    assert_eq!(
        look(&format!("{RULE}\r\n❯\u{a0}abc\r\n"), &claude()),
        Field::Absent
    );
}

#[test]
fn an_empty_screen_has_no_field() {
    assert_eq!(look("", &claude()), Field::Absent);
}

#[test]
fn a_profile_without_a_frame_and_with_a_dialog_text() {
    let profile = Profile {
        name: "other".into(),
        prompt: "›".into(),
        framed: false,
        dialog: vec!["Allow command?".into()],
        input_when_busy: false,
        hint: Vec::new(),
    };
    assert_eq!(look("log line\r\n› ", &profile), Field::Empty);
    assert_eq!(look("log line\r\n› ls", &profile), Field::Text);
    assert_eq!(look("Allow command?\r\n› ", &profile), Field::Absent);
    // No hint in the profile: each dim text is text (#451).
    assert_eq!(
        look("log line\r\n› \x1b[2mType here\x1b[m", &profile),
        Field::Text
    );
}

fn read_text(bytes: &str, profile: &Profile) -> (Field, String) {
    let mut parser = vt100::Parser::new(12, 60, 0);
    parser.process(bytes.as_bytes());
    read(parser.screen(), profile)
}

#[test]
fn dim_text_that_is_not_a_hint_is_text() {
    // The screen of #451: text of the user that the tool draws dim.
    let screen = format!("{RULE}\r\n❯\u{a0}\x1b[2msome text already typed\x1b[0m\r\n{RULE}\r\n");
    assert_eq!(
        read_text(&screen, &claude()),
        (Field::Text, "sometextalreadytyped".into())
    );
    // Also during a turn, and dim text after a hint-like start.
    let turn_dim = "❯\u{a0}\x1b[2mPress up to edit queued messages and more\x1b[0m";
    assert_eq!(look(&turn(turn_dim), &claude()), Field::Text);
    let unquoted = format!("{RULE}\r\n❯\u{a0}\x1b[2mTry this\x1b[0m\r\n{RULE}\r\n");
    assert_eq!(look(&unquoted, &claude()), Field::Text);
}

#[test]
fn the_field_text_has_the_typed_line_and_each_dim_text() {
    // A typed line next to dim text of the hint form: the text keeps both,
    // because a hint and dim text of the user look the same (PR #471).
    let screen = format!("{RULE}\r\n❯\u{a0}D1 \x1b[2mTry \"fix lint errors\"\x1b[0m\r\n{RULE}\r\n");
    let both_hint = (Field::Text, "D1Try\"fixlinterrors\"".to_string());
    assert_eq!(read_text(&screen, &claude()), both_hint);
    // Dim text of the user next to the typed line: both are text.
    let both = format!("{RULE}\r\n❯\u{a0}\x1b[2mold \x1b[0mD1\r\n{RULE}\r\n");
    assert_eq!(read_text(&both, &claude()), (Field::Text, "oldD1".into()));
    // A line that wraps onto a second row of the field.
    let wrapped = format!("{RULE}\r\n❯\u{a0}one two\r\n  three\r\n{RULE}\r\n");
    assert_eq!(
        read_text(&wrapped, &claude()),
        (Field::Text, "onetwothree".into())
    );
    assert_eq!(read_text(&idle(), &claude()), (Field::Empty, String::new()));
    assert_eq!(read_text("", &claude()), (Field::Absent, String::new()));
}

#[test]
fn hint_patterns() {
    assert!(matches("Try \"*\"", "Try \"fix lint errors\""));
    assert!(matches("Try \"*\"", "Try \"\""));
    assert!(!matches("Try \"*\"", "Try this"));
    assert!(!matches("Try \"*\"", "Try \"x\" and more"));
    assert!(!matches("Try \"*\"", "Try \""));
    assert!(matches("a*b*c", "a-b-c"));
    assert!(matches("a*b*c", "abc"));
    assert!(!matches("a*b*c", "a-c-b"));
    assert!(matches("Press up", "Press  up"));
    assert!(!matches("Press up", "Press up now"));
    assert!(matches("*", "anything"));
}

fn text_of(bytes: &str, cols: u16) -> String {
    let mut parser = vt100::Parser::new(12, cols, 0);
    parser.process(bytes.as_bytes());
    read(parser.screen(), &claude()).1
}

#[test]
fn the_field_text_is_the_typed_line_without_white_space() {
    // #453: the text of the field, not the prompt, the frame or the hint.
    let typed = "❯\u{a0}Say the word WALRUS.";
    assert_eq!(text_of(&turn(typed), 60), visible("Say the word WALRUS."));
    assert_eq!(text_of(&idle(), 60), "", "a dim hint is not text");
    // A long line that wraps, with the next rows indented.
    let screen = format!("{RULE}\r\n❯\u{a0}run the tests and\r\n  then stop\r\n{RULE}\r\n");
    assert_eq!(text_of(&screen, 60), visible("run the tests and then stop"));
    let long = "[coor direct · from boss · seq 9] run the tests ".repeat(3);
    let screen = format!("banner\r\n{RULE}\r\n❯\u{a0}{long}\r\n{RULE}\r\n");
    assert_eq!(text_of(&screen, 60), visible(&long));
}

#[test]
fn a_different_text_in_the_field_is_not_the_typed_line() {
    // Text that the tool put into the field, or a menu at the left edge
    // between two frame lines.
    let menu = format!("{RULE}\r\n❯\u{a0}1. Yes\r\n{RULE}\r\n");
    assert_eq!(look(&menu, &claude()), Field::Text);
    assert_ne!(text_of(&menu, 60), visible("[coor nudge] read the log"));
    let more = format!("{RULE}\r\n❯\u{a0}D1 and more\r\n{RULE}\r\n");
    assert_ne!(text_of(&more, 60), visible("D1"));
    assert_eq!(text_of("", 60), "", "no field");
}

#[test]
fn only_claude_has_a_built_in_profile() {
    for tool in ["codex", "agy", "pi", "opencode", "run.sh", ""] {
        assert!(Profile::built_in(tool).is_none(), "{tool}");
    }
}
