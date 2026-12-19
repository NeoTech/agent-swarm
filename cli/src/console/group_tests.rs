//! Tests of the state filter of the To field (#508) with Crossterm key codes and the Ratatui TestBackend.
use super::super::{
    model::{Mode, Model},
    view,
};
use super::{filter_of, LARGE_GROUP};
use crate::{error::CoorError, send::SendOptions};
use crossterm::event::KeyCode;
use ratatui::{backend::TestBackend, buffer::Cell, Terminal};
use serde_json::{json, Value};

const NOW: i64 = 1_000_000;

/// `working` holds a live issue lease, so its Doing line is not idle.
fn snapshot(agents: &[&str], working: &[&str]) -> Value {
    let agents: Vec<Value> = agents
        .iter()
        .map(|id| json!({"agent_id":id,"role":"worker","live_state":"live"}))
        .collect();
    let leases: Vec<Value> = working
        .iter()
        .enumerate()
        .map(|(n, id)| {
            json!({"holder":id,"key":format!("issue:{}", n + 1),"kind":"work",
                "taken_ms":NOW - 1000,"expires_ms":NOW + 60_000})
        })
        .collect();
    json!({"agents":agents,"leases":leases,"broker_time":NOW,"last_seq":0,"messages":[],
        "aliases":[{"agent_id":"two","name":"Pilot"}]})
}

fn model(agents: &[&str], working: &[&str]) -> Model {
    let mut model = Model::new("example/repo");
    model.snapshot(snapshot(agents, working)).unwrap();
    model
}

fn screen(model: &Model) -> String {
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    terminal.draw(|frame| view::draw(frame, model)).unwrap();
    let cells = &terminal.backend().buffer().content;
    cells
        .chunks(120)
        .map(|row| row.iter().map(Cell::symbol).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn press(model: &mut Model, code: KeyCode) -> Option<SendOptions> {
    model.key(code).unwrap()
}

fn text(model: &mut Model, text: &str) {
    for c in text.chars() {
        press(model, KeyCode::Char(c));
    }
}

/// Open the modal, type `to` in the To field and `body` in the body, then press Enter.
fn compose(model: &mut Model, to: &str, body: &str) -> Option<SendOptions> {
    press(model, KeyCode::Char('m'));
    press(model, KeyCode::Tab);
    text(model, to);
    press(model, KeyCode::Tab);
    text(model, body);
    press(model, KeyCode::Enter)
}

/// The receivers of all sends, with the broker answer `Ok` for each.
fn send_all(model: &mut Model, first: SendOptions) -> Vec<SendOptions> {
    let mut sent = vec![first];
    while let Some(next) = model.sent(Ok(())) {
        assert!(sent.len() < 100, "the group send does not end");
        sent.push(next);
    }
    sent
}

#[test]
fn the_to_field_takes_the_filter_idle_by_its_name_and_by_its_token() {
    for typed in ["idle", "IDLE", "state:idle", "state:"] {
        let mut m = model(&["one", "two", "three"], &["three"]);
        press(&mut m, KeyCode::Char('m'));
        press(&mut m, KeyCode::Tab);
        text(&mut m, typed);
        assert_eq!(m.target, "state:idle", "{typed}");
        let shown = screen(&m);
        assert!(shown.contains("Idle: 2 agents [state:idle]"), "{shown}");
    }
    // A text that names an agent still finds the agent; the filter does not take its place.
    let mut m = model(&["one", "two", "three"], &[]);
    press(&mut m, KeyCode::Char('m'));
    press(&mut m, KeyCode::Tab);
    text(&mut m, "t");
    assert_eq!(m.target, "two");
}

#[test]
fn one_send_gives_one_message_for_each_idle_agent_and_none_for_a_working_agent() {
    let mut m = model(&["one", "two", "three"], &["three"]);
    assert!(compose(&mut m, "idle", "take the next audit").is_none());
    assert!(m.mode == Mode::Confirm, "the confirmation comes first");
    let first = press(&mut m, KeyCode::Char('y')).expect("y does not send");
    let sent = send_all(&mut m, first);
    let to: Vec<&str> = sent.iter().map(|o| o.to.as_str()).collect();
    assert_eq!(to, ["one", "two"]);
    assert!(sent.iter().all(|o| o.message == "take the next audit"));
    // Each message has its own retry key, as a single send.
    assert!(sent.iter().all(|o| o.nonce.is_some()));
    assert_ne!(sent[0].nonce, sent[1].nonce);
    assert!(matches!(m.mode, Mode::Sent(_)));
    let shown = screen(&m);
    assert!(
        shown.contains("Sent to 2 of 2 agents (Idle): one, Pilot."),
        "{shown}"
    );
    assert!(m.body.is_empty());
}

#[test]
fn the_confirmation_shows_the_count_and_the_names_and_another_key_cancels() {
    let mut m = model(&["one", "two", "three"], &["one"]);
    compose(&mut m, "idle", "hello");
    let shown = screen(&m);
    assert!(
        shown.contains("Send to 2 agents (Idle): Pilot, three?"),
        "{shown}"
    );
    assert!(press(&mut m, KeyCode::Char('n')).is_none());
    assert!(m.mode == Mode::Compose);
    assert!(!m.in_group());
    assert_eq!(m.body, "hello", "a cancel keeps the draft");
    let shown = screen(&m);
    assert!(
        shown.contains("Group send canceled. Nothing was sent."),
        "{shown}"
    );
}

#[test]
fn an_agent_that_changed_state_after_the_dialog_opened_is_checked_again() {
    let mut m = model(&["one", "two", "three"], &[]);
    compose(&mut m, "idle", "hello");
    // `two` takes an issue between the question and the confirmation.
    m.snapshot(snapshot(&["one", "two", "three"], &["two"]))
        .unwrap();
    let first = press(&mut m, KeyCode::Char('y')).unwrap();
    assert_eq!(first.to, "one");
    // `three` takes an issue while the message to `one` is in transit.
    m.snapshot(snapshot(&["one", "two", "three"], &["two", "three"]))
        .unwrap();
    assert!(m.sent(Ok(())).is_none(), "no send to an agent that works");
    let note = m.group.note.clone().unwrap_or_default();
    assert_eq!(
        note,
        "Sent to 1 of 3 agents (Idle): one. \
         Skipped: Pilot (not Idle at send time), three (not Idle at send time)."
    );
    let shown = screen(&m);
    assert!(
        shown.contains("Sent to 1 of 3 agents (Idle): one."),
        "{shown}"
    );
}

#[test]
fn an_agent_that_became_idle_after_the_question_gets_no_message() {
    let mut m = model(&["one", "two"], &["two"]);
    compose(&mut m, "idle", "hello");
    m.snapshot(snapshot(&["one", "two"], &[])).unwrap();
    let first = press(&mut m, KeyCode::Char('y')).unwrap();
    let to: Vec<String> = send_all(&mut m, first).into_iter().map(|o| o.to).collect();
    assert_eq!(to, ["one"], "only the confirmed names get the message");
}

#[test]
fn the_limit_of_a_large_group_is_ten_and_above_it_a_second_confirmation_is_needed() {
    assert_eq!(LARGE_GROUP, 10);
    let ids: Vec<String> = (0..=LARGE_GROUP).map(|n| format!("agent-{n}")).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let mut m = model(&ids, &[]);
    compose(&mut m, "idle", "hello");
    assert!(
        press(&mut m, KeyCode::Char('y')).is_none(),
        "one y is not enough"
    );
    assert!(m.mode == Mode::Confirm);
    assert!(screen(&m).contains("11 agents is more than 10. Press y again"));
    let first = press(&mut m, KeyCode::Char('y')).unwrap();
    assert_eq!(send_all(&mut m, first).len(), LARGE_GROUP + 1);
    // At the limit one y sends.
    let mut m = model(&ids[..LARGE_GROUP], &[]);
    compose(&mut m, "idle", "hello");
    assert!(press(&mut m, KeyCode::Char('y')).is_some());
    // Any other key at the second question sends nothing.
    let mut m = model(&ids, &[]);
    compose(&mut m, "idle", "hello");
    press(&mut m, KeyCode::Char('y'));
    assert!(press(&mut m, KeyCode::Esc).is_none());
    assert!(!m.in_group());
}

#[test]
fn a_filter_that_matches_no_agent_sends_nothing_and_says_so() {
    let mut m = model(&["one", "two"], &["one", "two"]);
    assert!(compose(&mut m, "idle", "hello").is_none());
    assert!(m.mode == Mode::Compose);
    assert!(!m.in_group());
    let shown = screen(&m);
    assert!(
        shown.contains("No agent is Idle. Nothing was sent."),
        "{shown}"
    );
}

#[test]
fn a_failed_send_keeps_its_retry_key_and_a_new_send_continues_the_group() {
    let mut m = model(&["one", "two"], &[]);
    compose(&mut m, "idle", "hello");
    let first = press(&mut m, KeyCode::Char('y')).unwrap();
    assert!(m
        .sent(Err(CoorError::Transport("no route".into())))
        .is_none());
    assert!(m.mode == Mode::Compose);
    let shown = screen(&m);
    assert!(shown.contains("Not sent to one"), "{shown}");
    let again = press(&mut m, KeyCode::Enter).expect("Enter does not retry");
    assert_eq!((again.to.as_str(), &again.nonce), ("one", &first.nonce));
    let rest: Vec<String> = send_all(&mut m, again).into_iter().map(|o| o.to).collect();
    assert_eq!(rest, ["one", "two"]);
}

#[test]
fn idle_is_the_doing_rule_without_gone_agents_services_and_this_console() {
    let mut m = Model::new("example/repo");
    m.snapshot(json!({"agents":[
        {"agent_id":"free","role":"worker","live_state":"live"},
        {"agent_id":"quiet","role":"worker","live_state":"idle"},
        {"agent_id":"left","role":"worker","live_state":"gone"},
        {"agent_id":"reader-1","role":"reader","live_state":"live"},
        {"agent_id":"me","role":"console","live_state":"live"},
        {"agent_id":"busy","role":"worker","live_state":"live"},
        {"agent_id":"slot","role":"worker","live_state":"live"}],
        "leases":[{"holder":"busy","key":"issue:7","kind":"work","expires_ms":NOW + 1}],
        "queue":{"entries":[{"agent":"slot","kind":"review","pr":4,"state":"active",
            "expires_at":NOW + 1}]},
        "broker_time":NOW,"last_seq":0,"messages":[]}))
        .unwrap();
    m.me = "me".into();
    let filter = filter_of("state:idle").unwrap();
    assert_eq!(m.members(filter), ["free", "quiet"]);
    // A gone agent that g shows is still not Idle.
    m.show_gone = true;
    assert_eq!(m.members(filter), ["free", "quiet"]);
}

#[test]
fn a_single_named_send_is_not_a_group_send() {
    let mut m = model(&["one", "two"], &[]);
    let options = compose(&mut m, "one", "hello").expect("a named send waits");
    assert_eq!(options.to, "one");
    assert!(!m.in_group());
    assert!(m.sent(Ok(())).is_none());
    assert!(screen(&m).contains("Sent to one. Message stored."));
}
