//! Tests of the built-in codex profile of `coor wrap` (screen.rs, NeoTech/agent-swarm#521); the screens are made from the texts of the issue (codex-cli 0.179: a `›` composer between two frame lines, the dim placeholder `Ask Codex to do anything`, the busy text `esc to interrupt`), ECMA-48.
use super::*;

fn codex() -> Profile {
    Profile::built_in("codex").unwrap()
}

fn read_text(bytes: &str, cols: u16) -> (Field, String) {
    let mut parser = vt100::Parser::new(16, cols, 0);
    parser.process(bytes.as_bytes());
    read(parser.screen(), &codex())
}

const RULE: &str = "\x1b[2m────────────────────────────────────────────────────────────\x1b[0m";

/// The lower rows of a Codex session: a line of the transcript, the status
/// row (`status`, may be empty), the composer with `field` and the footer.
fn screen(status: &str, field: &str) -> String {
    format!(
        "• Ran cargo test\r\n\r\n{status}\r\n{RULE}\r\n{field}\r\n{RULE}\r\n  \x1b[2m? for shortcuts\x1b[0m"
    )
}

const PLACEHOLDER: &str = "› \x1b[2mAsk Codex to do anything\x1b[0m";
const WORKING: &str = "• Working (12s • esc to interrupt)";

#[test]
fn the_built_in_codex_profile_is_the_live_profile_of_the_issue() {
    // The `[wrap.tool.codex]` profile of #521 (prompt, framed,
    // dim_is_suggestion, input_when_busy) with the defaults of the file.
    let profile = codex();
    assert_eq!(profile.name, "codex");
    assert_eq!(profile.prompt, "›");
    assert!(profile.framed && profile.dim_is_suggestion && profile.input_when_busy);
    assert!(profile.dialog.is_empty() && profile.hint.is_empty());
    assert_eq!((profile.paste_mark, profile.bracketed_paste), (None, false));
}

#[test]
fn the_idle_composer_with_the_dim_placeholder_is_empty() {
    assert_eq!(read_text(&screen("", PLACEHOLDER), 60).0, Field::Empty);
    // With no placeholder too.
    assert_eq!(read_text(&screen("", "› "), 60).0, Field::Empty);
}

#[test]
fn the_composer_during_a_turn_is_read_as_when_idle() {
    // The composer stays while Codex works: empty, and the typed text.
    assert_eq!(read_text(&screen(WORKING, PLACEHOLDER), 60).0, Field::Empty);
    let typed = read_text(&screen(WORKING, "› [coor nudge] read the log"), 60);
    assert_eq!(typed, (Field::Text, visible("[coor nudge] read the log")));
}

#[test]
fn a_long_line_that_wraps_inside_the_frame_is_the_whole_text() {
    let line = "[coor direct · from boss · seq 9] run the tests of the cli and send the result";
    let (head, tail) = line.split_at(line.char_indices().nth(56).unwrap().0);
    let field = format!("› {head}\r\n  {tail}");
    let (state, text) = read_text(&screen(WORKING, &field), 60);
    assert_eq!(state, Field::Text);
    assert_eq!(compare(&text, &visible(line), None), Typed::Line);
}

#[test]
fn text_of_the_user_is_other_text_for_a_typed_line() {
    let (state, text) = read_text(&screen("", "› fix the build"), 60);
    assert_eq!(state, Field::Text);
    let line = visible("[coor nudge] read the log");
    assert_eq!(compare(&text, &line, None), Typed::Other);
}

#[test]
fn a_numbered_menu_with_the_codex_cursor_is_not_the_composer() {
    // A selection (folder trust, approval) has the focus: also with an
    // empty composer on the same screen.
    let menu = "Allow this?\r\n\r\n› 1. Yes\r\n  2. No\r\n\r\n";
    assert_eq!(read_text(menu, 60).0, Field::Absent);
    let both = format!("{menu}{}", screen("", "› "));
    assert_eq!(read_text(&both, 60).0, Field::Absent);
}
