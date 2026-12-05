//! Tests of the footer, the help overlay and the search keys (issue #311) with the Ratatui TestBackend.
use super::{
    model::{Mode, Model},
    view,
};
use crossterm::event::KeyCode;
use ratatui::{backend::TestBackend, Terminal};
use serde_json::json;

fn fixture() -> Model {
    let mut model = Model::new("example/repo");
    model
        .snapshot(json!({
            "broker_time": 1_798_848_000_000_i64, "last_seq": 0, "messages": [],
            "agents": [{"agent_id":"one","role":"worker"}, {"agent_id":"two","role":"worker"}],
        }))
        .unwrap();
    model
}

fn screen(model: &Model, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| view::draw(frame, model)).unwrap();
    terminal
        .backend()
        .buffer()
        .content
        .chunks(usize::from(width))
        .map(|row| row.iter().map(|cell| cell.symbol()).collect())
        .collect()
}

/// The key list: the bottom border of the status box.
fn footer(model: &Model, width: u16) -> String {
    screen(model, width, 30).pop().unwrap()
}

fn press(model: &mut Model, keys: &[KeyCode]) {
    for key in keys {
        model.key(*key).unwrap();
    }
}

#[test]
fn the_footer_follows_the_view() {
    let mut model = fixture();
    assert!(footer(&model, 200).contains("f kind"));
    press(&mut model, &[KeyCode::Char('v'); 4]);
    let audit = footer(&model, 200);
    assert!(audit.contains("f operation"), "{audit}");
    assert!(!audit.contains("f kind"), "{audit}");
}

#[test]
fn a_wide_footer_has_each_view_key_and_question_mark_is_last() {
    let line = footer(&fixture(), 250);
    for part in ["m message", "d doing", "s services", "R retired", "g gone"] {
        assert!(line.contains(part), "{part}: {line}");
    }
    for width in [60, 80, 100, 250] {
        let line = footer(&fixture(), width);
        let end = line.trim_end_matches(['─', '┘']);
        assert!(end.ends_with("? help"), "{width}: {line}");
    }
}

#[test]
fn help_keeps_the_status_line_and_the_send_box_at_80x24() {
    let mut model = fixture();
    press(&mut model, &[KeyCode::Char('?')]);
    let text = screen(&model, 80, 24).join("\n");
    assert!(text.contains("Help"), "{text}");
    assert!(text.contains("Feed current"), "{text}");
    assert!(text.contains("Send: m agent"), "{text}");
}

#[test]
fn help_scrolls_to_the_last_role_line_and_back_at_80x24() {
    let mut model = fixture();
    press(&mut model, &[KeyCode::Char('?')]);
    let top = screen(&model, 80, 24).join("\n");
    assert!(top.contains("Global"), "{top}");
    assert!(!top.contains("shows the current owner"), "{top}");
    press(&mut model, &[KeyCode::Down]);
    assert_ne!(screen(&model, 80, 24).join("\n"), top);
    press(&mut model, &[KeyCode::Up]);
    assert_eq!(screen(&model, 80, 24).join("\n"), top);
    for _ in 0..20 {
        press(&mut model, &[KeyCode::PageDown]);
        screen(&model, 80, 24);
    }
    let end = screen(&model, 80, 24).join("\n");
    assert!(end.contains("shows the current owner"), "{end}");
    // The scroll stops at the end: one step back changes the screen at once.
    press(&mut model, &[KeyCode::Up]);
    assert_ne!(screen(&model, 80, 24).join("\n"), end);
    // The next open starts at the top.
    press(&mut model, &[KeyCode::Esc, KeyCode::Char('?')]);
    assert_eq!(screen(&model, 80, 24).join("\n"), top);
}

#[test]
fn keys_in_help_do_not_act_on_the_panes_below() {
    let mut model = fixture();
    press(&mut model, &[KeyCode::Char('?')]);
    press(
        &mut model,
        &[KeyCode::Down, KeyCode::Char('m'), KeyCode::Char('v')],
    );
    assert!(model.help && model.mode == Mode::Browse);
    assert_eq!((model.selected, model.panel), (0, 0));
    press(&mut model, &[KeyCode::Char('?')]);
    assert!(!model.help);
}

#[test]
fn slash_keeps_the_old_search_for_an_edit_and_enter_keeps_it() {
    let mut model = fixture();
    model.search = "on".into();
    press(
        &mut model,
        &[KeyCode::Char('/'), KeyCode::Char('e'), KeyCode::Enter],
    );
    assert_eq!(model.search, "one");
    assert!(model.mode == Mode::Browse);
}

#[test]
fn esc_in_search_clears_it() {
    let mut model = fixture();
    model.search = "one".into();
    press(&mut model, &[KeyCode::Char('/'), KeyCode::Esc]);
    assert_eq!(model.search, "");
    assert!(model.mode == Mode::Browse);
    assert_eq!(model.agents().len(), 2);
    // Esc also clears the text that was typed in this search.
    press(
        &mut model,
        &[KeyCode::Char('/'), KeyCode::Char('x'), KeyCode::Esc],
    );
    assert_eq!(model.search, "");
}
