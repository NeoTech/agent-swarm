//! Tests of the send modal (issue #300) with the Ratatui TestBackend and Crossterm key codes.
use super::{
    model::{Mode, Model},
    view,
};
use crate::{error::CoorError, send::SendOptions};
use crossterm::event::KeyCode;
use ratatui::{backend::TestBackend, buffer::Cell, Terminal};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn snapshot(agents: &[&str]) -> Value {
    let agents: Vec<Value> = agents
        .iter()
        .map(|id| json!({"agent_id":id,"role":"worker"}))
        .collect();
    json!({"agents":agents,"last_seq":0,"messages":[],"aliases":[{"agent_id":"two","name":"Pilot"}]})
}

fn fixture() -> Model {
    let mut model = Model::new("example/repo");
    model.snapshot(snapshot(&["one", "two", "three"])).unwrap();
    model
}

fn rows(model: &Model, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| view::draw(frame, model)).unwrap();
    let cells = &terminal.backend().buffer().content;
    cells
        .chunks(usize::from(width))
        .map(|row| row.iter().map(Cell::symbol).collect())
        .collect()
}

fn screen(model: &Model) -> String {
    rows(model, 100, 30).join("\n")
}

/// The screen without the status box (the last four rows): the modal is here.
fn above_status(model: &Model) -> String {
    rows(model, 100, 30)[..26].join("\n")
}

fn press(model: &mut Model, code: KeyCode) -> Option<SendOptions> {
    model.key(code).unwrap()
}

fn text(model: &mut Model, text: &str) {
    for c in text.chars() {
        press(model, KeyCode::Char(c));
    }
}

#[test]
fn the_send_form_takes_no_part_of_the_screen_until_it_opens() {
    let mut model = fixture();
    let shown = screen(&model);
    assert!(!shown.contains("Each channel reader"), "{shown}");
    press(&mut model, KeyCode::Char('m'));
    let shown = screen(&model);
    assert!(shown.contains("Each channel reader"), "{shown}");
    // The box is centred, and the view behind it stays.
    let title = shown.lines().find(|line| line.contains("┌Send")).unwrap();
    let left = title.chars().position(|c| c == '┌').unwrap();
    assert!(left >= 10, "{shown}");
    assert!(shown.contains("Fleet (3)"), "{shown}");
    press(&mut model, KeyCode::Esc);
    assert!(!screen(&model).contains("Each channel reader"));
}

#[test]
fn a_message_to_the_selected_agent_takes_one_key_the_text_and_enter() {
    let mut model = fixture();
    press(&mut model, KeyCode::Tab);
    press(&mut model, KeyCode::Down);
    press(&mut model, KeyCode::Char('m'));
    text(&mut model, "rebase");
    let options = press(&mut model, KeyCode::Enter).expect("Enter does not send");
    assert_eq!(
        (options.to.as_str(), options.message.as_str()),
        ("two", "rebase")
    );
}

#[test]
fn the_view_behind_the_modal_keeps_updating() {
    let mut model = fixture();
    press(&mut model, KeyCode::Char('m'));
    text(&mut model, "draft");
    model
        .snapshot(snapshot(&["one", "two", "three", "four"]))
        .unwrap();
    let shown = screen(&model);
    assert!(shown.contains("Fleet (4)"), "{shown}");
    assert!(shown.contains("draft"), "{shown}");
    assert_eq!(model.target, "one");
}

#[test]
fn the_key_text_of_the_modal_is_the_text_of_the_key_table() {
    let mut model = fixture();
    press(&mut model, KeyCode::Char('m'));
    let body = above_status(&model);
    assert!(body.contains("Enter send"), "{body}");
    press(&mut model, KeyCode::Tab);
    // In the To field, Enter goes to the body. It does not send.
    let to = above_status(&model);
    assert!(to.contains("Enter next"), "{to}");
    assert!(!to.contains("Enter send"), "{to}");
    // A send that waits for its retry holds F2, so no text of the modal names it.
    press(&mut model, KeyCode::Tab);
    text(&mut model, "x");
    press(&mut model, KeyCode::Enter);
    model.sent(Err(CoorError::Transport("no route".into())));
    let retry = above_status(&model);
    assert!(!retry.contains("F2"), "{retry}");
    press(&mut model, KeyCode::Tab);
    let retry = above_status(&model);
    assert!(!retry.contains("F2"), "{retry}");
    assert!(!retry.contains("Up/Down pick"), "{retry}");
}

#[test]
fn the_modal_shows_that_the_message_is_stored_and_then_closes() {
    let mut model = fixture();
    press(&mut model, KeyCode::Char('m'));
    text(&mut model, "hello");
    press(&mut model, KeyCode::Enter).unwrap();
    model.sent(Ok(()));
    let shown = above_status(&model);
    assert!(shown.contains("┌Send"), "{shown}");
    assert!(shown.contains("Sent to one. Message stored."), "{shown}");
    model.expire(Instant::now() + Duration::from_secs(3));
    let shown = above_status(&model);
    assert!(!shown.contains("┌Send"), "{shown}");
    assert!(model.mode == Mode::Browse);
}

#[test]
fn enter_or_esc_closes_the_result_at_once() {
    for key in [KeyCode::Enter, KeyCode::Esc] {
        let mut model = fixture();
        press(&mut model, KeyCode::Char('m'));
        text(&mut model, "hello");
        press(&mut model, KeyCode::Enter).unwrap();
        model.sent(Ok(()));
        assert!(press(&mut model, key).is_none());
        assert!(model.mode == Mode::Browse);
        assert!(!above_status(&model).contains("┌Send"));
    }
}

#[test]
fn a_refused_send_keeps_the_text_and_shows_the_reason_in_the_modal() {
    let mut model = fixture();
    press(&mut model, KeyCode::Char('m'));
    text(&mut model, "please wait");
    let first = press(&mut model, KeyCode::Enter).unwrap();
    model.sent(Err(CoorError::Transport("no route".into())));
    // A snapshot and a long wait do not remove the reason.
    model.snapshot(snapshot(&["one", "two", "three"])).unwrap();
    model.expire(Instant::now() + Duration::from_secs(3600));
    let shown = above_status(&model);
    assert!(shown.contains("connection failed: no route"), "{shown}");
    assert!(shown.contains("please wait"), "{shown}");
    // The reason is also there after a close and a new open.
    press(&mut model, KeyCode::Esc);
    press(&mut model, KeyCode::Char('m'));
    let shown = above_status(&model);
    assert!(shown.contains("connection failed: no route"), "{shown}");
    let second = press(&mut model, KeyCode::Enter).unwrap();
    assert_eq!(second.nonce, first.nonce);
}

#[test]
fn a_refusal_before_the_send_shows_in_the_modal() {
    let mut model = fixture();
    press(&mut model, KeyCode::Char('m'));
    text(&mut model, "see <host>");
    assert!(press(&mut model, KeyCode::Enter).is_none());
    let shown = above_status(&model);
    assert!(shown.contains("Fill each <placeholder>"), "{shown}");
    assert!(shown.contains("see <host>"), "{shown}");
    // An edit removes the old reason.
    press(&mut model, KeyCode::Backspace);
    assert!(!above_status(&model).contains("Fill each <placeholder>"));
}

#[test]
fn the_to_field_searches_by_name_and_id() {
    for (typed, expected) in [
        ("pil", "two"),
        ("PILOT", "two"),
        ("thr", "three"),
        ("all", "all"),
        // No match: the text is the address.
        ("group:build", "group:build"),
    ] {
        let mut model = fixture();
        press(&mut model, KeyCode::Char('m'));
        press(&mut model, KeyCode::Tab);
        text(&mut model, typed);
        assert_eq!(model.target, expected, "{typed}");
        assert!(press(&mut model, KeyCode::Enter).is_none());
        assert!(model.mode == Mode::Compose);
        assert_eq!(model.target, expected, "{typed}");
    }
}

#[test]
fn up_and_down_move_in_the_matches_of_the_search() {
    let mut model = fixture();
    press(&mut model, KeyCode::Char('m'));
    press(&mut model, KeyCode::Tab);
    // "t" matches two (Pilot) and three.
    text(&mut model, "t");
    assert_eq!(model.target, "two");
    let shown = above_status(&model);
    assert!(shown.contains("> Pilot [two]"), "{shown}");
    assert!(shown.contains("three"), "{shown}");
    press(&mut model, KeyCode::Down);
    assert_eq!(model.target, "three");
    press(&mut model, KeyCode::Down);
    assert_eq!(model.target, "two");
    press(&mut model, KeyCode::Up);
    assert_eq!(model.target, "three");
}

#[test]
fn erase_in_the_to_field_does_not_leave_a_hidden_recipient() {
    let mut model = fixture();
    press(&mut model, KeyCode::Char('m'));
    press(&mut model, KeyCode::Tab);
    press(&mut model, KeyCode::Backspace);
    assert_eq!(model.target, "");
    text(&mut model, "th");
    press(&mut model, KeyCode::Backspace);
    press(&mut model, KeyCode::Backspace);
    assert_eq!(model.target, "");
    press(&mut model, KeyCode::Tab);
    text(&mut model, "x");
    assert!(press(&mut model, KeyCode::Enter).is_none());
}

#[test]
fn with_no_agent_the_modal_opens_in_the_to_field() {
    let mut model = Model::new("example/repo");
    model.snapshot(snapshot(&[])).unwrap();
    press(&mut model, KeyCode::Char('m'));
    assert!(model.mode == Mode::Target);
}

#[test]
fn the_modal_keeps_the_field_the_end_of_the_text_and_the_keys_at_80x24() {
    let mut model = fixture();
    press(&mut model, KeyCode::Char('m'));
    text(&mut model, &"word ".repeat(300));
    text(&mut model, "LAST");
    let shown = rows(&model, 80, 24).join("\n");
    assert!(shown.contains("To: one"), "{shown}");
    assert!(shown.contains("LAST_"), "{shown}");
    assert!(shown.contains("Enter send"), "{shown}");
    // A very small terminal must not stop the console.
    for (width, height) in [(1, 1), (12, 6), (30, 10)] {
        rows(&model, width, height);
    }
}
