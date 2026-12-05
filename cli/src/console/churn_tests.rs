//! Tests of the TUI churn display (issue #264): the same data as worker/test/web_console_churn.test.mjs, on a Ratatui TestBackend.
use super::super::{model::Model, view};
use super::reason;
use ratatui::{backend::TestBackend, style::Color, Terminal};
use serde_json::{json, Value};

const NOW: i64 = 1_798_848_000_000;

fn model(churn: Value) -> Model {
    let mut model = Model::new("example/repo");
    let mut snapshot = json!({
        "broker_time": NOW,
        "agents": [
            {"agent_id": "one", "role": "worker", "last_seen": "2027-01-01T23:55:00Z", "streams": 1, "unread": 0},
            {"agent_id": "two", "role": "worker", "last_seen": "2027-01-01T23:55:00Z", "streams": 1, "unread": 0}
        ],
        "aliases": [{"agent_id": "one", "name": "Pilot"}],
        "leases": [
            {"key": "issue:2646", "holder": "one", "kind": "work", "taken_ms": NOW - 60_000, "expires_ms": NOW + 60_000},
            {"key": "issue:7", "holder": "two", "kind": "work", "taken_ms": NOW - 60_000, "expires_ms": NOW + 60_000}
        ],
        "queue": {"entries": []},
        "last_seq": 2,
        "messages": [
            {"v":1,"seq":1,"channel":"example/repo","kind":"lease","ts":"2027-01-01T23:55:00Z","from":"one","to":"all","body":"lease change",
             "lease":{"op":"release","key":"issue:2646","holder":"one","reason":"needs a person: test evidence"}},
            {"v":1,"seq":2,"channel":"example/repo","kind":"lease","ts":"2027-01-01T23:56:00Z","from":"two","to":"all","body":"lease change",
             "lease":{"op":"release","key":"issue:7","holder":"two"}}
        ]
    });
    if !churn.is_null() {
        snapshot["churn"] = churn;
    }
    model.snapshot(snapshot).unwrap();
    model
}
fn churning() -> Value {
    json!([
        {"key": "issue:2646", "cycles": 4, "agents": ["one", "two"], "last_ms": NOW - 120_000,
         "last_reason": "needs a person: test evidence",
         "reasons": [{"reason": "needs a person: test evidence", "count": 3}, {"reason": "blocked", "count": 1}]},
        {"key": "bad", "cycles": "many", "agents": [], "last_ms": NOW},
        {"key": "issue:9", "cycles": 3, "agents": ["two"], "last_ms": NOW - 60_000, "last_reason": null, "reasons": []}
    ])
}
fn screen(model: &Model) -> (String, ratatui::buffer::Buffer) {
    let mut terminal = Terminal::new(TestBackend::new(159, 40)).unwrap();
    terminal.draw(|frame| view::draw(frame, model)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    let text = buffer
        .content
        .chunks(159)
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    (text, buffer)
}

#[test]
fn the_box_lists_each_valid_item_with_agents_reasons_and_counts() {
    let model = model(churning());
    assert_eq!(
        model.churn().len(),
        2,
        "an item with a bad field is skipped"
    );
    let lines: Vec<String> = model
        .churn_lines()
        .iter()
        .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect();
    assert_eq!(lines.len(), 3);
    assert!(
        lines[0].starts_with("issue:2646 · 4 cycles · Pilot, two · last "),
        "{}",
        lines[0]
    );
    assert!(lines[0].ends_with(" · last reason: needs a person: test evidence"));
    assert_eq!(
        lines[1],
        "  Reasons: needs a person: test evidence (3); blocked (1)"
    );
    assert!(lines[2].starts_with("issue:9 · 3 cycles · two · last "));
    assert!(!lines[2].contains("reason"), "no reason, no reason text");
    let (text, _) = screen(&model);
    assert!(text.contains("Churning (2)"), "{text}");
}

#[test]
fn the_box_is_hidden_without_churn_and_with_an_older_broker() {
    for churn in [json!([]), Value::Null] {
        let model = model(churn);
        assert!(model.churn_lines().is_empty());
        let (text, _) = screen(&model);
        assert!(!text.contains("Churning"), "{text}");
        assert!(!text.contains(" churn"), "{text}");
    }
}

#[test]
fn a_churning_lease_has_a_red_badge_in_the_fleet_and_the_leases_view() {
    let mut model = model(churning());
    // Issue #310: the lease lines of an agent are in its detail.
    model.cursor.focus = super::super::cursor::Focus::Fleet;
    model.profile = true;
    let (text, buffer) = screen(&model);
    let row = text
        .lines()
        .position(|line| line.contains("issue:2646 | 1 min churn"))
        .unwrap_or_else(|| panic!("no badge in the fleet:\n{text}"));
    let column = text.lines().nth(row).unwrap().find(" churn").unwrap();
    let cell = buffer
        .content
        .get(row * 159 + text.lines().nth(row).unwrap()[..column].chars().count() + 1)
        .unwrap();
    assert_eq!(cell.fg, Color::Red);
    assert!(!text.contains("issue:7 | 1 min churn"), "{text}");
    model.profile = false;
    model.panel = 1;
    let (text, _) = screen(&model);
    assert!(text.contains("issue:2646 | 1 min | Pilot churn"), "{text}");
}

#[test]
fn the_message_list_shows_the_release_reason() {
    assert_eq!(
        reason(&json!({"op": "release", "key": "issue:1", "reason": "blocked"})),
        " - blocked"
    );
    assert_eq!(reason(&json!({"op": "release", "key": "issue:1"})), "");
    let (text, _) = screen(&model(Value::Null));
    assert!(
        text.contains("released issue:2646 - needs a person: test evidence"),
        "{text}"
    );
    assert!(text.contains("released issue:7 "), "{text}");
}

#[test]
fn a_reason_with_terminal_control_characters_is_cleaned() {
    let model = model(json!([
        {"key": "issue:2646", "cycles": 3, "agents": ["one"], "last_ms": NOW,
         "last_reason": "bad\u{1b}[2Jtext", "reasons": [{"reason": "bad\u{1b}[2Jtext", "count": 3}]}
    ]));
    let lines: Vec<String> = model
        .churn_lines()
        .iter()
        .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect();
    assert!(
        lines.iter().all(|line| !line.contains('\u{1b}')),
        "{lines:?}"
    );
}
