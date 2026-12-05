//! More tests of the pane cursors (issue #309): other views, the open message, filters and small terminals.
use super::{fixture, marked, press, screen, snapshot, view, NOW};
use crossterm::event::KeyCode;
use ratatui::{backend::TestBackend, Terminal};
use serde_json::json;

#[test]
fn a_small_terminal_does_not_stop_the_console_with_a_cursor_above_end() {
    let mut model = fixture(30);
    press(&mut model, &[KeyCode::Up, KeyCode::Up]);
    for height in 1..24 {
        for width in [1, 20, 100] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| view::draw(frame, &model)).unwrap();
        }
    }
}

#[test]
fn the_open_message_stays_when_a_snapshot_adds_messages() {
    let mut model = fixture(3);
    press(&mut model, &[KeyCode::Enter]);
    model
        .snapshot(snapshot(&["one", "two", "three"], 4, 4))
        .unwrap();
    let text = screen(&model);
    assert!(text.contains("\"seq\": 3"), "{text}");
    assert!(text.contains("1 new | End"), "{text}");
    press(&mut model, &[KeyCode::Esc]);
    assert_eq!(marked(&model), Some(3));
}

#[test]
fn closing_the_newest_message_follows_again() {
    let mut model = fixture(3);
    press(&mut model, &[KeyCode::Enter, KeyCode::Enter]);
    model
        .snapshot(snapshot(&["one", "two", "three"], 4, 4))
        .unwrap();
    assert_eq!(marked(&model), Some(4));
}

#[test]
fn the_new_count_goes_down_as_the_cursor_reads_the_new_messages() {
    let mut model = fixture(3);
    press(&mut model, &[KeyCode::Up]);
    model
        .snapshot(snapshot(&["one", "two", "three"], 4, 6))
        .unwrap();
    press(&mut model, &[KeyCode::Down, KeyCode::Down]);
    assert_eq!(marked(&model), Some(4));
    assert!(screen(&model).contains("2 new | End"));
}

#[test]
fn a_search_that_hides_the_cursor_message_does_not_lose_it() {
    let mut model = fixture(30);
    press(&mut model, &[KeyCode::Home, KeyCode::Down]);
    model.search = "note 01".into();
    assert_eq!(marked(&model), Some(10));
    model.search.clear();
    assert_eq!(marked(&model), Some(2));
}

#[test]
fn enter_does_nothing_while_the_fleet_has_the_focus() {
    let mut model = fixture(3);
    press(&mut model, &[KeyCode::Tab, KeyCode::Enter]);
    assert!(!model.expanded);
}

#[test]
fn page_home_and_end_move_in_the_fleet() {
    let mut model = super::super::model::Model::new("example/repo");
    let ids: Vec<String> = (0..40).map(|n| format!("agent-{n:02}")).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    model.snapshot(snapshot(&ids, 1, 1)).unwrap();
    press(&mut model, &[KeyCode::Tab, KeyCode::PageDown]);
    assert!(model.selected > 1 && model.selected < 39, "one page");
    press(&mut model, &[KeyCode::PageUp]);
    assert_eq!(model.selected, 0);
    press(&mut model, &[KeyCode::End]);
    assert_eq!(model.agent(), "agent-39");
    press(&mut model, &[KeyCode::Home]);
    assert_eq!(model.agent(), "agent-00");
}

#[test]
fn the_lease_cursor_stays_on_its_lease_and_the_event_cursor_on_its_event() {
    let mut model = fixture(1);
    let leases = |keys: &[u64]| {
        keys.iter()
            .map(|n| json!({"key":format!("issue:{n}"),"holder":"one","expires_ms":NOW + 900_000}))
            .collect::<Vec<_>>()
    };
    let events = |seqs: &[u64]| {
        seqs.iter()
            .map(|n| json!({"seq":n,"agent":"one","event":format!("event{n}"),"ts":0}))
            .collect::<Vec<_>>()
    };
    model.data["leases"] = json!(leases(&[1, 2, 3]));
    model.data["activity"] = json!(events(&[3, 2, 1]));
    let line = |text: &str| {
        text.lines()
            .find(|line| line.contains("┃> "))
            .unwrap_or_default()
            .to_owned()
    };
    press(&mut model, &[KeyCode::Char('2'), KeyCode::Down]);
    assert!(line(&screen(&model)).contains("issue:2"));
    model.data["leases"] = json!(leases(&[9, 1, 2, 3]));
    assert!(line(&screen(&model)).contains("issue:2"));
    // Connections shows the newest first: End is the top and Home the bottom.
    press(&mut model, &[KeyCode::Char('4'), KeyCode::Home]);
    assert!(line(&screen(&model)).contains("event1"));
    press(&mut model, &[KeyCode::Up]);
    model.data["activity"] = json!(events(&[4, 3, 2, 1]));
    assert!(line(&screen(&model)).contains("event2"));
    press(&mut model, &[KeyCode::End]);
    model.data["activity"] = json!(events(&[5, 4, 3, 2, 1]));
    assert!(line(&screen(&model)).contains("event5"));
}
