//! Tests of the agent detail, the message detail and the message actions (issue #312) with the Ratatui TestBackend.
use super::{
    github::{Fetch, Issue},
    model::{Mode, Model},
    view,
};
use crossterm::event::KeyCode;
use ratatui::{backend::TestBackend, Terminal};
use serde_json::{json, Value};
use std::time::Instant;

const NOW: i64 = 1_798_848_000_000;

fn agent(id: &str) -> Value {
    json!({"agent_id":id,"role":"worker","live_state":"live","streams":1,"unread":0,
        "client_version":"0.1.6","last_seen":"2027-01-01T23:55:00Z"})
}

fn message(seq: u64, from: &str, to: &str, body: &str) -> Value {
    json!({"v":1,"seq":seq,"channel":"example/repo","kind":"msg","ts":"2027-01-01T23:55:00Z",
        "from":from,"to":to,"body":body})
}

fn lease_message(seq: u64, from: &str, key: &str) -> Value {
    let mut value = message(seq, from, "all", &format!("{from} took {key}"));
    value["kind"] = json!("lease");
    value["lease"] =
        json!({"op":"take","key":key,"kind":"work","holder":from,"lease_id":"abcdefgh"});
    value
}

fn lease(key: &str, holder: &str) -> Value {
    json!({"key":key,"holder":holder,"kind":"work","taken_ms":NOW - 600_000,
        "expires_ms":NOW + 900_000})
}

/// Three agents; `al` is a part of `alpha`. `alpha` holds nothing.
fn fixture(messages: Vec<Value>) -> Model {
    let mut model = Model::new("example/repo");
    model
        .snapshot(json!({
            "broker_time": NOW, "last_seq": messages.len(),
            "agents": [agent("alpha"), agent("al"), agent("bravo")],
            "leases": [lease("issue:41", "al"), lease("issue:42", "bravo")],
            "churn": [{"key":"issue:42","cycles":4,"last_ms":NOW,"agents":["bravo"]}],
            "messages": messages,
        }))
        .unwrap();
    model
}

fn screen(model: &Model, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| view::draw(frame, model)).unwrap();
    terminal
        .backend()
        .buffer()
        .content
        .chunks(usize::from(width))
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn press(model: &mut Model, keys: &[KeyCode]) {
    for key in keys {
        screen(model, 120, 40);
        model.key(*key).unwrap();
    }
}

fn open_agent(model: &mut Model, down: usize) {
    press(model, &[KeyCode::Tab]);
    press(model, &vec![KeyCode::Down; down]);
    press(model, &[KeyCode::Enter]);
}

#[test]
fn the_detail_of_an_agent_with_no_lease_has_the_version_and_its_last_messages() {
    let mut messages: Vec<Value> = (1..=12)
        .map(|seq| message(seq, "alpha", "al", &format!("note-{seq:02}")))
        .collect();
    messages.push(message(13, "bravo", "al", "not-for-alpha"));
    messages.push(message(14, "bravo", "alpha", "to-alpha"));
    let mut model = fixture(messages);
    model.panel = 1;
    open_agent(&mut model, 0);
    let text = screen(&model, 120, 40);
    assert!(text.contains("Agent alpha"), "{text}");
    assert!(text.contains("version: v0.1.6"), "{text}");
    assert!(text.contains("Leases: none"), "{text}");
    // The last 10 from or to the agent, and no other.
    assert!(
        text.contains("note-04") && text.contains("to-alpha"),
        "{text}"
    );
    assert!(!text.contains("note-03"), "{text}");
    assert!(!text.contains("not-for-alpha"), "{text}");
    press(&mut model, &[KeyCode::Esc]);
    assert_eq!(model.agent(), "alpha");
    assert!(!screen(&model, 120, 40).contains("Agent alpha"));
}

#[test]
fn the_detail_of_an_agent_with_a_pr_lease_has_the_pr_url() {
    let mut model = fixture(Vec::new());
    let issue = Issue {
        pr: true,
        title: "Add the view".into(),
        ..Issue::default()
    };
    model.github_loaded(41, Fetch::Data(Some(issue)), Instant::now());
    open_agent(&mut model, 1);
    let text = screen(&model, 120, 40);
    assert!(text.contains("pr:41 Add the view | 10 min"), "{text}");
    assert!(
        text.contains("https://github.com/example/repo/pull/41"),
        "{text}"
    );
}

#[test]
fn the_detail_of_an_agent_with_a_churning_lease_has_the_badge_and_the_issue_url() {
    let mut model = fixture(Vec::new());
    open_agent(&mut model, 2);
    // At 180 columns the detail is in the third column and the messages stay.
    for (width, height) in [(120, 40), (180, 50)] {
        let text = screen(&model, width, height);
        assert!(text.contains("issue:42 | 10 min churn"), "{text}");
        assert!(text.contains("github.com/example/repo/issues/42"), "{text}");
    }
    let wide = screen(&model, 180, 50);
    assert!(
        wide.contains("Agent bravo") && wide.contains("Messages (0)"),
        "{wide}"
    );
}

#[test]
fn a_message_detail_wraps_the_body_and_removes_control_characters() {
    let body = format!(
        "first \u{1b}[2Jline\r\nsecond\tline\n{} END-OF-BODY",
        "word ".repeat(40)
    );
    let mut model = fixture(vec![message(1, "al", "all", &body)]);
    press(&mut model, &[KeyCode::Enter]);
    let text = screen(&model, 120, 40);
    assert!(text.contains("from: al"), "{text}");
    assert!(text.contains("to: all"), "{text}");
    assert!(text.contains("first [2Jline"), "{text}");
    assert!(text.contains("second line"), "{text}");
    assert!(text.contains("END-OF-BODY"), "{text}");
    assert!(
        !text.contains('\u{1b}') && !text.contains("\\u001b"),
        "{text}"
    );
    // `x` changes between the text and the raw JSON.
    press(&mut model, &[KeyCode::Char('x')]);
    assert!(screen(&model, 120, 40).contains("\"body\":"));
    press(&mut model, &[KeyCode::Char('x')]);
    assert!(!screen(&model, 120, 40).contains("\"body\":"));
}

#[test]
fn a_lease_message_detail_has_the_lease_fields_and_the_issue_url() {
    let mut model = fixture(vec![lease_message(1, "al", "issue:41")]);
    press(&mut model, &[KeyCode::Enter]);
    let text = screen(&model, 120, 40);
    assert!(text.contains("op: take"), "{text}");
    assert!(text.contains("key: issue:41"), "{text}");
    assert!(
        text.contains("https://github.com/example/repo/issues/41"),
        "{text}"
    );
}

#[test]
fn a_answers_the_exact_sender_and_not_the_first_text_match() {
    let mut model = fixture(vec![
        message(1, "al", "all", "question"),
        message(2, "bravo", "all", "other"),
    ]);
    press(&mut model, &[KeyCode::Up, KeyCode::Char('a')]);
    assert!(model.mode == Mode::Compose);
    assert_eq!(model.target, "al");
    assert!(screen(&model, 120, 40).contains("To: al "));
}

#[test]
fn an_open_message_stays_when_the_cursor_reaches_the_newest_one() {
    let first = vec![
        message(1, "al", "all", "one"),
        message(2, "bravo", "all", "two"),
    ];
    let mut model = fixture(first);
    press(&mut model, &[KeyCode::Up, KeyCode::Enter, KeyCode::Down]);
    let mut data = model.data.clone();
    data["messages"] = json!([message(3, "alpha", "all", "three")]);
    data["last_seq"] = json!(3);
    model.snapshot(data).unwrap();
    press(&mut model, &[KeyCode::Char('a')]);
    assert_eq!(model.target, "bravo");
}

#[path = "detail_more_tests.rs"]
mod more;
