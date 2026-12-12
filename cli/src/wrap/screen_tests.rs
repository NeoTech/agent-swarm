//! Tests of the input field state in `coor wrap` (screen.rs, NeoTech/agent-swarm#446, #464); screens of Claude Code 2.1.346, ECMA-48.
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
        paste_mark: None,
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

#[test]
fn the_field_state_has_a_name_for_the_log() {
    let names = [Field::Empty, Field::Text, Field::Absent].map(Field::name);
    assert_eq!(names, ["empty", "text", "absent"]);
}

/// The trace of the lower rows (#476) tells the frame, the prompt row and
/// the counts of text and dim cells, and never the text of a row.
#[test]
fn the_shape_of_the_screen_has_counts_and_no_text() {
    let mut parser = vt100::Parser::new(6, 30, 0);
    let rule = "──────────────────────────────";
    parser.process(
        format!("SECRET above\r\n{rule}\r\n❯\u{a0}SECRET typed\r\n{rule}\r\n\x1b[2mhint\x1b[0m")
            .as_bytes(),
    );
    let shape = shape(parser.screen(), &claude());
    assert_eq!(
        shape,
        "screen 30x6, cursor 4,4, alternate false, rows \
         0:t11/d0 | 1:frame | 2:prompt t12/d0 | 3:frame | 4:t0/d4 | 5:."
    );
    assert!(!shape.contains("SECRET"));
    // A screen with more rows: only the lower 12 rows.
    let tall = vt100::Parser::new(40, 30, 0);
    let shape = super::shape(tall.screen(), &claude());
    assert!(shape.contains("rows 28:. |"), "{shape}");
    assert!(shape.ends_with("39:."), "{shape}");
}

/// The first field row compared with a typed line (#476).
#[test]
fn the_first_field_row_is_compared_with_the_typed_line() {
    let line = "[coor nudge] You have new coor messages. Read the new lines of /x/monitor.log";
    let read = |row: &str| {
        let mut parser = vt100::Parser::new(8, 30, 0);
        parser.process(format!("{RULE}\r\n❯\u{a0}{row}\r\n{RULE}").as_bytes());
        typed(parser.screen(), &claude(), line)
    };
    // The narrow row shows only the start; the rest is on the next rows.
    assert_eq!(read("[coor nudge] You have new"), Typed::Line);
    assert_eq!(read("[coo"), Typed::Start);
    assert_eq!(read(""), Typed::Start);
    assert_eq!(read("hello"), Typed::Other);
    assert_eq!(read("x[coor nudge]"), Typed::Other);
    // A short line proves itself when it shows whole.
    let mut parser = vt100::Parser::new(8, 30, 0);
    parser.process(format!("{RULE}\r\n❯\u{a0}D1\r\n{RULE}").as_bytes());
    assert_eq!(typed(parser.screen(), &claude(), "D1"), Typed::Line);
    assert_eq!(typed(parser.screen(), &claude(), "other"), Typed::Other);
    // No field: no proof.
    let empty = vt100::Parser::new(8, 30, 0);
    assert_eq!(typed(empty.screen(), &claude(), line), Typed::Start);
}

/// Claude Code 2.1.346 shows a long typed line (1241 characters, #476) as a
/// paste mark in the field. For a long line it proves the typed line.
#[test]
fn the_paste_mark_of_claude_is_the_long_typed_line() {
    let long = format!("[coor direct · from boss] {}", "word ".repeat(240));
    let read = |row: &str, line: &str, profile: &Profile| {
        let mut parser = vt100::Parser::new(8, 60, 0);
        parser.process(format!("{RULE}\r\n❯\u{a0}{row}\r\n{RULE}").as_bytes());
        typed(parser.screen(), profile, line)
    };
    for row in ["[Pasted text #1]", "[Pasted text #2 +3 lines]"] {
        assert_eq!(read(row, &long, &claude()), Typed::Line, "{row}");
    }
    // A short line never becomes the mark: the mark is other text.
    assert_eq!(read("[Pasted text #1]", "D1", &claude()), Typed::Other);
    // A profile with no paste mark reads the mark as other text.
    let other = Profile {
        paste_mark: None,
        ..claude()
    };
    assert_eq!(read("[Pasted text #1]", &long, &other), Typed::Other);
}
