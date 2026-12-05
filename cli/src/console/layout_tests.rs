//! Tests of the narrow, normal and wide layouts (issue #310) with the Ratatui TestBackend.
use super::{cursor::Focus, model::Model, view};
use crossterm::event::KeyCode;
use ratatui::{backend::TestBackend, Terminal};
use serde_json::{json, Value};

const NOW: i64 = 1_798_848_000_000;

/// Twelve agents, each with a status and a live lease, as a busy fleet.
fn fixture() -> Model {
    let ids: Vec<String> = (1..=12).map(|n| format!("agent-{n:02}")).collect();
    let agents: Vec<Value> = ids
        .iter()
        .map(|id| {
            json!({"agent_id":id,"role":"worker","live_state":"live","streams":1,"unread":0,
                "last_seen":"2027-01-01T23:55:00Z",
                "status":{"state":"session","since":"2027-01-01T23:40:00Z"}})
        })
        .collect();
    let leases: Vec<Value> = ids
        .iter()
        .enumerate()
        .map(|(n, id)| {
            json!({"key":format!("issue:{}", 100 + n),"holder":id,"kind":"work",
                "taken_ms":NOW - 600_000,"expires_ms":NOW + 900_000})
        })
        .collect();
    let mut model = Model::new("example/repo");
    model
        .snapshot(json!({
            "broker_time": NOW, "last_seq": 1, "agents": agents, "leases": leases,
            "messages": [{"v":1,"seq":1,"channel":"example/repo","kind":"msg",
                "ts":"2027-01-01T23:55:00Z","from":"agent-01","to":"all",
                "body":"rebased and CI runs; END-OF-BODY"}],
        }))
        .unwrap();
    model
}

fn rows(model: &Model, width: u16, height: u16) -> Vec<String> {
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

fn screen(model: &Model, width: u16, height: u16) -> String {
    rows(model, width, height).join("\n")
}

/// Each key comes after a draw at this size, as in the event loop.
fn press(model: &mut Model, size: (u16, u16), keys: &[KeyCode]) {
    for key in keys {
        screen(model, size.0, size.1);
        model.key(*key).unwrap();
    }
}

/// The detail of the selected agent, alone on a narrow screen.
pub(super) fn agent_detail(model: &mut Model) -> String {
    let before = (model.cursor.focus, model.profile);
    (model.cursor.focus, model.profile) = (Focus::Fleet, true);
    let text = screen(model, 90, 40);
    (model.cursor.focus, model.profile) = before;
    text
}

fn agents_shown(text: &str) -> usize {
    (1..=12)
        .filter(|n| text.contains(&format!("agent-{n:02} (worker)")))
        .count()
}

#[test]
fn at_80x24_the_fleet_shows_at_least_8_agents() {
    let mut model = fixture();
    press(&mut model, (80, 24), &[KeyCode::Tab]);
    let text = screen(&model, 80, 24);
    assert!(agents_shown(&text) >= 8, "{text}");
    // The selected entry opens its detail lines under it.
    assert!(text.contains("issue:100 | 10 min"), "{text}");
    assert!(!text.contains("issue:101 | 10 min"), "{text}");
}

#[test]
fn a_narrow_terminal_shows_one_pane_with_a_tab_line() {
    let mut model = fixture();
    let text = screen(&model, 80, 24);
    assert!(text.contains("[1 Messages]"), "{text}");
    assert!(!text.contains("Fleet (12)"), "{text}");
    // The message line has the full width.
    assert!(text.contains("END-OF-BODY"), "{text}");
    press(&mut model, (80, 24), &[KeyCode::Tab]);
    let text = screen(&model, 80, 24);
    assert!(text.contains("[Fleet]"), "{text}");
    assert!(text.contains("Fleet (12)"), "{text}");
    assert!(!text.contains("END-OF-BODY"), "{text}");
    // A view key shows that view.
    press(&mut model, (80, 24), &[KeyCode::Char('2')]);
    let text = screen(&model, 80, 24);
    assert!(text.contains("[2 Leases]"), "{text}");
    assert!(text.contains("Leases (12)"), "{text}");
}

#[test]
fn a_normal_terminal_has_compact_entries_and_opens_the_agent_in_the_view_pane() {
    let mut model = fixture();
    let text = screen(&model, 120, 40);
    assert!(text.contains("Fleet (12)"), "{text}");
    assert!(text.contains("Messages (1)"), "{text}");
    assert_eq!(agents_shown(&text), 12, "{text}");
    assert!(!text.contains("min ago"), "{text}");
    let open = [KeyCode::Tab, KeyCode::Down, KeyCode::Enter];
    press(&mut model, (120, 40), &open);
    let text = screen(&model, 120, 40);
    assert!(text.contains("Agent agent-02"), "{text}");
    assert!(text.contains("issue:101 | 10 min"), "{text}");
    assert!(text.contains("min ago"), "{text}");
    press(&mut model, (120, 40), &[KeyCode::Esc]);
    assert!(screen(&model, 120, 40).contains("Messages (1)"));
}

#[test]
fn a_wide_terminal_has_a_detail_column_that_follows_the_selection() {
    let mut model = fixture();
    let text = screen(&model, 180, 50);
    assert!(text.contains("Detail: message"), "{text}");
    assert!(text.contains("seq: 1"), "{text}");
    press(&mut model, (180, 50), &[KeyCode::Tab, KeyCode::Down]);
    let text = screen(&model, 180, 50);
    assert!(text.contains("Detail: agent"), "{text}");
    assert!(text.contains("issue:101 | 10 min"), "{text}");
    assert!(text.contains("Messages (1)"), "{text}");
    press(&mut model, (180, 50), &[KeyCode::Down]);
    assert!(screen(&model, 180, 50).contains("issue:102 | 10 min"));
}

#[test]
fn the_header_and_the_footer_are_one_line_each() {
    let mut model = fixture();
    model.feed_current();
    for (width, height) in [(80, 24), (120, 40), (180, 50)] {
        let text = rows(&model, width, height);
        assert!(text[0].contains("example/repo | broker"), "{}", text[0]);
        let last = text.last().unwrap();
        assert!(last.starts_with("Feed current."), "{last}");
        assert!(last.trim_end().ends_with("? help"), "{last}");
        // A pane starts right under the header, or under the tab line of a narrow terminal.
        let pane = if width < 100 { 2 } else { 1 };
        assert!(text[pane].starts_with(['┌', '┏']), "{}", text[pane]);
        assert!(text[text.len() - 2].starts_with(['└', '┗']));
    }
    // The header names only the filters that are on.
    assert!(!rows(&model, 120, 40)[0].contains("role"));
    let filters = [KeyCode::Char('r'), KeyCode::Char('f')];
    press(&mut model, (120, 40), &filters);
    let header = rows(&model, 120, 40)[0].clone();
    assert!(header.contains("role worker | kind msg"), "{header}");
}

#[test]
fn under_60x16_the_console_shows_only_the_minimum_size() {
    let model = fixture();
    for (width, height) in [(59, 16), (60, 15), (59, 15)] {
        let text = rows(&model, width, height);
        assert_eq!(text[0].trim_end(), "Terminal too small: need 60x16");
        assert!(
            text[1..].iter().all(|row| row.trim().is_empty()),
            "{text:?}"
        );
    }
    assert!(!screen(&model, 60, 16).contains("too small"));
}

#[path = "layout_more_tests.rs"]
mod more;

#[path = "arrange_tests.rs"]
mod arrange;
