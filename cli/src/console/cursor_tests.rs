//! Tests of pane focus, the cursor, page keys and view keys (issue #309) with the Ratatui TestBackend.
use super::{model::Model, view};
use crossterm::event::KeyCode;
use ratatui::{backend::TestBackend, Terminal};
use serde_json::{json, Value};

const NOW: i64 = 1_798_848_000_000;

fn message(seq: u64) -> Value {
    json!({"v":1,"seq":seq,"channel":"example/repo","kind":"msg","ts":"time",
        "from":"one","to":"all","body":format!("note {seq:03}")})
}

fn snapshot(agents: &[&str], from: u64, to: u64) -> Value {
    let agents: Vec<Value> = agents
        .iter()
        .map(|id| json!({"agent_id":id,"role":"worker"}))
        .collect();
    json!({"broker_time": NOW, "last_seq": to, "agents": agents,
        "messages": (from..=to).map(message).collect::<Vec<_>>()})
}

fn fixture(messages: u64) -> Model {
    let mut model = Model::new("example/repo");
    model
        .snapshot(snapshot(&["one", "two", "three"], 1, messages))
        .unwrap();
    model
}

fn screen(model: &Model) -> String {
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| view::draw(frame, model)).unwrap();
    terminal
        .backend()
        .buffer()
        .content
        .chunks(100)
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Each key comes after a draw, as in the event loop: the draw sets the page size.
fn press(model: &mut Model, keys: &[KeyCode]) {
    for key in keys {
        screen(model);
        model.key(*key).unwrap();
    }
}

/// The message with the cursor mark, if the screen shows one.
fn marked(model: &Model) -> Option<u64> {
    let text = screen(model);
    let rest = text.split("> * ").nth(1)?;
    rest.split_whitespace().next()?.parse().ok()
}

#[test]
fn the_message_cursor_is_marked_and_moves_with_arrows_and_k_j() {
    let mut model = fixture(5);
    assert_eq!(marked(&model), Some(5));
    press(&mut model, &[KeyCode::Up, KeyCode::Char('k')]);
    assert_eq!(marked(&model), Some(3));
    press(&mut model, &[KeyCode::Char('j')]);
    assert_eq!(marked(&model), Some(4));
}

#[test]
fn the_cursor_stays_on_the_same_message_when_a_snapshot_adds_messages() {
    let mut model = fixture(40);
    press(&mut model, &[KeyCode::Up, KeyCode::Up]);
    assert_eq!(marked(&model), Some(38));
    let before = screen(&model);
    model
        .snapshot(snapshot(&["one", "two", "three"], 41, 43))
        .unwrap();
    assert_eq!(marked(&model), Some(38));
    let after = screen(&model);
    assert!(after.contains("3 new | End"), "{after}");
    assert!(!before.contains("new | End"), "{before}");
    // The lines do not move under the reader.
    let row = |text: &str| text.lines().position(|line| line.contains("note 038"));
    assert_eq!(row(&before), row(&after));
    press(&mut model, &[KeyCode::End]);
    assert_eq!(marked(&model), Some(43));
    assert!(!screen(&model).contains("new | End"));
    // At End the cursor follows the newest message.
    model
        .snapshot(snapshot(&["one", "two", "three"], 44, 44))
        .unwrap();
    assert_eq!(marked(&model), Some(44));
}

#[test]
fn page_keys_move_one_page_and_home_goes_to_the_oldest_message() {
    let mut model = fixture(100);
    press(&mut model, &[KeyCode::PageUp]);
    let page = 100 - marked(&model).unwrap();
    assert!(page > 5, "one page, not {page} line");
    press(&mut model, &[KeyCode::PageDown]);
    assert_eq!(marked(&model), Some(100));
    press(&mut model, &[KeyCode::Home]);
    assert_eq!(marked(&model), Some(1));
}

#[test]
fn number_keys_select_a_view_directly() {
    let mut model = fixture(1);
    for (key, title) in [
        ('5', "Audit ("),
        ('2', "Leases ("),
        ('3', "Traffic"),
        ('4', "Connections"),
        ('1', "Messages ("),
    ] {
        press(&mut model, &[KeyCode::Char(key)]);
        let text = screen(&model);
        assert!(text.contains(title), "{key}: {text}");
    }
}

#[test]
fn tab_marks_the_focused_pane_and_the_arrows_act_in_it() {
    let mut model = fixture(5);
    // The thick border is on the Messages pane first.
    let text = screen(&model);
    assert!(
        text.contains("┏Messages") && text.contains("┌Fleet"),
        "{text}"
    );
    press(&mut model, &[KeyCode::Tab]);
    let text = screen(&model);
    assert!(
        text.contains("┏Fleet") && text.contains("┌Messages"),
        "{text}"
    );
    press(&mut model, &[KeyCode::Down]);
    assert_eq!((model.agent(), marked(&model)), ("two", Some(5)));
    press(&mut model, &[KeyCode::BackTab, KeyCode::Up]);
    assert!(screen(&model).contains("┏Messages"));
    assert_eq!((model.agent(), marked(&model)), ("two", Some(4)));
}

#[test]
fn the_selection_stays_on_the_same_agent_when_the_fleet_order_changes() {
    let mut model = fixture(1);
    press(&mut model, &[KeyCode::Tab, KeyCode::Down]);
    assert_eq!(model.agent(), "two");
    model
        .snapshot(snapshot(&["three", "one", "two"], 2, 2))
        .unwrap();
    assert_eq!(model.agent(), "two");
}

#[path = "cursor_more_tests.rs"]
mod more;
