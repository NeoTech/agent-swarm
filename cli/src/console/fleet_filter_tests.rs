//! Tests of the search and of the fleet filter (issue #301) with the Ratatui TestBackend.
use super::{
    github::{Fetch, Issue},
    model::Model,
    view,
};
use crossterm::event::KeyCode;
use ratatui::{backend::TestBackend, buffer::Buffer, style::Modifier, Terminal};
use serde_json::{json, Value};
use std::time::Instant;

const NOW: i64 = 1_798_848_000_000;
/// Wide enough that the fleet column does not cut a line.
const WIDTH: u16 = 200;

fn agent(id: &str) -> Value {
    json!({"agent_id":id,"role":"worker","live_state":"live","streams":1,"unread":0,
        "last_seen":"2027-01-01T23:55:00Z"})
}

fn snapshot(agents: Vec<Value>) -> Value {
    json!({"broker_time": NOW, "last_seq": 1, "agents": agents,
        "aliases": [{"agent_id":"gh-7","name":"Pilot"}],
        "leases": [
            {"key":"issue:40","holder":"gh-7","expires_ms":NOW + 900_000},
            {"key":"issue:99","holder":"scout","expires_ms":NOW - 1}
        ],
        "queue": {"entries":[{"kind":"review","pr":12,"state":"active","agent":"scout",
            "expires_at":NOW + 900_000}]},
        "messages": [{"v":1,"seq":1,"channel":"example/repo","kind":"msg","ts":"time",
            "from":"scout","to":"all","body":"hello fleet"}]})
}

/// Pilot holds issue:40, scout holds the review slot of PR 12 and is at its usage limit.
fn fixture() -> Model {
    let mut pilot = agent("gh-7");
    pilot["owner"] = json!("octocat");
    let mut scout = agent("scout");
    scout["role"] = json!("coordinator");
    scout["status"] =
        json!({"state":"limited","since":"2027-01-01T23:50:00Z","text":"back at noon"});
    let mut model = Model::new("example/repo");
    model.snapshot(snapshot(vec![pilot, scout])).unwrap();
    model
}

/// `count` plain agents and one with the id `needle-agent`, in the middle.
fn crowd(count: usize) -> Vec<Value> {
    let mut agents: Vec<Value> = (0..count).map(|n| agent(&format!("w-{n:03}"))).collect();
    agents.insert(count / 2, agent("needle-agent"));
    agents
}

fn press(model: &mut Model, keys: &[KeyCode]) {
    for key in keys {
        model.key(*key).unwrap();
    }
}

fn type_text(model: &mut Model, text: &str) {
    for ch in text.chars() {
        press(model, &[KeyCode::Char(ch)]);
    }
}

/// Focus the Fleet pane, then `/` and the text.
fn filtered(mut model: Model, text: &str) -> Model {
    press(&mut model, &[KeyCode::Tab, KeyCode::Char('/')]);
    type_text(&mut model, text);
    model
}

fn ids(model: &Model) -> Vec<String> {
    model
        .agents()
        .iter()
        .map(|a| a["agent_id"].as_str().unwrap_or("").to_owned())
        .collect()
}

fn buffer(model: &Model) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, 40)).unwrap();
    terminal.draw(|frame| view::draw(frame, model)).unwrap();
    terminal.backend().buffer().clone()
}

fn screen(model: &Model) -> String {
    buffer(model).content.iter().map(|c| c.symbol()).collect()
}

/// The texts of the reversed cells, one for each run.
fn highlighted(model: &Model) -> Vec<String> {
    let mut runs = vec![String::new()];
    for cell in &buffer(model).content {
        if cell.modifier.contains(Modifier::REVERSED) {
            if let Some(run) = runs.last_mut() {
                run.push_str(cell.symbol());
            }
        } else if runs.last().is_some_and(|run| !run.is_empty()) {
            runs.push(String::new());
        }
    }
    runs.retain(|run| !run.is_empty());
    runs
}

#[test]
fn a_field_name_of_the_broker_answer_matches_no_agent() {
    for word in ["streams", "agent_id", "last_seen", "expires"] {
        let model = filtered(fixture(), word);
        assert!(ids(&model).is_empty(), "{word}: {:?}", ids(&model));
    }
}

#[test]
fn each_word_must_match_in_any_order_without_case() {
    assert_eq!(ids(&filtered(fixture(), "WORK pil")), ["gh-7"]);
    assert!(ids(&filtered(fixture(), "pil coord")).is_empty());
}

#[test]
fn a_part_of_each_field_of_an_agent_matches() {
    for (word, want) in [
        ("h-7", "gh-7"),
        ("ilo", "gh-7"),
        ("ordinat", "scout"),
        ("octo", "gh-7"),
        // The shown status words, not only the state value of the broker.
        ("usage limit", "scout"),
        ("noon", "scout"),
        ("issue:40", "gh-7"),
        ("#40", "gh-7"),
        // The review slot of the queue is what this agent holds.
        ("#12", "scout"),
        ("review", "scout"),
    ] {
        assert_eq!(ids(&filtered(fixture(), word)), [want], "{word}");
    }
}

#[test]
fn an_expired_lease_does_not_match() {
    assert!(ids(&filtered(fixture(), "issue:99")).is_empty());
}

#[test]
fn a_lease_on_a_pull_request_matches_the_shown_pr_key_and_title() {
    let mut model = fixture();
    let issue = Issue {
        pr: true,
        title: "Quicker fleet search".into(),
        ..Issue::default()
    };
    model
        .doing
        .github
        .loaded(40, Fetch::Data(Some(issue)), Instant::now());
    press(&mut model, &[KeyCode::Tab]);
    for word in ["pr:40", "quicker"] {
        press(&mut model, &[KeyCode::Char('/')]);
        type_text(&mut model, word);
        assert_eq!(ids(&model), ["gh-7"], "{word}");
        press(&mut model, &[KeyCode::Esc]);
    }
}

#[test]
fn the_matched_text_is_highlighted() {
    assert!(highlighted(&fixture()).is_empty());
    let runs = highlighted(&filtered(fixture(), "PIL #40"));
    assert!(runs.contains(&"Pil".to_owned()), "{runs:?}");
    assert!(runs.contains(&"#40".to_owned()), "{runs:?}");
    // The owner is not on a fleet line, so a match shows it.
    let model = filtered(fixture(), "octo");
    assert!(
        screen(&model).contains("owner octocat"),
        "{}",
        screen(&model)
    );
    assert_eq!(highlighted(&model), ["octo"]);
}

#[test]
fn the_fleet_title_shows_the_filter_and_the_count() {
    let model = filtered(fixture(), "pil");
    let text = screen(&model);
    assert!(text.contains("Fleet (1 of 2) /pil_"), "{text}");
}

#[test]
fn a_few_characters_find_one_worker_in_a_fleet_of_fifty_and_more() {
    let mut model = Model::new("example/repo");
    model.snapshot(snapshot(crowd(60))).unwrap();
    let model = filtered(model, "need");
    assert_eq!(ids(&model), ["needle-agent"]);
    assert_eq!(model.agent(), "needle-agent");
    assert!(screen(&model).contains("needle-agent (worker)"));
}

#[test]
fn the_selection_stays_on_the_same_agent_while_the_filter_narrows_the_list() {
    let mut model = fixture();
    let mut agents = crowd(6);
    agents.push(agent("w-needle"));
    model.snapshot(snapshot(agents)).unwrap();
    press(&mut model, &[KeyCode::Tab, KeyCode::End]);
    assert_eq!(model.agent(), "w-needle");
    press(&mut model, &[KeyCode::Char('/')]);
    type_text(&mut model, "needle");
    assert_eq!(ids(&model), ["needle-agent", "w-needle"]);
    assert_eq!(model.agent(), "w-needle");
    press(&mut model, &[KeyCode::Esc]);
    assert_eq!(model.agent(), "w-needle");
}

#[test]
fn the_filter_and_the_selection_survive_live_updates() {
    let mut model = Model::new("example/repo");
    model.snapshot(snapshot(crowd(50))).unwrap();
    let mut model = filtered(model, "w-00");
    press(&mut model, &[KeyCode::Enter, KeyCode::Down, KeyCode::Down]);
    assert_eq!(model.agent(), "w-002");
    let mut agents = crowd(50);
    agents.insert(0, agent("w-00-new"));
    model.snapshot(snapshot(agents)).unwrap();
    assert_eq!(model.agent(), "w-002");
    assert_eq!(ids(&model).len(), 11);
    assert!(screen(&model).contains("Fleet (11 of 52) /w-00"));
}

#[test]
fn enter_keeps_the_filter_slash_edits_it_and_esc_and_c_clear_it() {
    let mut model = filtered(fixture(), "pil");
    press(&mut model, &[KeyCode::Enter]);
    assert_eq!(ids(&model), ["gh-7"]);
    press(&mut model, &[KeyCode::Char('/'), KeyCode::Backspace]);
    assert!(screen(&model).contains("/pi_"));
    press(&mut model, &[KeyCode::Esc]);
    assert_eq!(ids(&model).len(), 2);
    press(&mut model, &[KeyCode::Char('/')]);
    type_text(&mut model, "pil");
    press(&mut model, &[KeyCode::Enter, KeyCode::Char('c')]);
    assert_eq!(ids(&model).len(), 2);
}

#[test]
fn the_fleet_filter_and_the_view_search_are_apart() {
    // The fleet filter leaves the messages.
    let model = filtered(fixture(), "pil");
    assert_eq!(model.visible().len(), 1);
    // The view search leaves the fleet.
    let mut model = fixture();
    press(&mut model, &[KeyCode::Char('/')]);
    type_text(&mut model, "hello");
    assert_eq!(ids(&model).len(), 2);
    assert_eq!(model.visible().len(), 1);
}

#[test]
fn the_view_search_matches_each_word_in_the_values_only() {
    for (text, count) in [
        ("fleet scout", 1),
        ("body", 0),
        ("channel", 0),
        ("fleet absent", 0),
    ] {
        let mut model = fixture();
        press(&mut model, &[KeyCode::Char('/')]);
        type_text(&mut model, text);
        assert_eq!(model.visible().len(), count, "{text}");
    }
}

#[test]
fn a_github_answer_that_adds_a_match_keeps_the_selection() {
    let mut model = Model::new("example/repo");
    model
        .snapshot(snapshot(vec![agent("gh-7"), agent("quicker-two")]))
        .unwrap();
    let mut model = filtered(model, "quicker");
    assert_eq!(model.agent(), "quicker-two");
    let issue = Issue {
        pr: true,
        title: "Quicker fleet search".into(),
        ..Issue::default()
    };
    model.github_loaded(40, Fetch::Data(Some(issue)), Instant::now());
    assert_eq!(ids(&model), ["gh-7", "quicker-two"]);
    assert_eq!(model.agent(), "quicker-two");
}
