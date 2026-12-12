//! Tests of the input field state in `coor wrap` (screen.rs, NeoTech/agent-swarm#446); screens of Claude Code 2.1.346, ECMA-48.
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
    };
    assert_eq!(look("log line\r\n› ", &profile), Field::Empty);
    assert_eq!(look("log line\r\n› ls", &profile), Field::Text);
    assert_eq!(look("Allow command?\r\n› ", &profile), Field::Absent);
}

#[test]
fn only_claude_has_a_built_in_profile() {
    for tool in ["codex", "agy", "pi", "opencode", "run.sh", ""] {
        assert!(Profile::built_in(tool).is_none(), "{tool}");
    }
}
