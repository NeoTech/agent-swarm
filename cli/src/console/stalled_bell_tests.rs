//! Tests of the stalled bell (issue #387) with the Ratatui TestBackend; the rule is in docs/console.md.
use super::{model::Model, view};
use crossterm::event::KeyCode;
use ratatui::{backend::TestBackend, Terminal};
use serde_json::{json, Value};

fn agent(id: &str, stalled: Option<bool>) -> Value {
    let mut status = json!({"state":"session","stale":false});
    if let Some(stalled) = stalled {
        status["stalled"] = json!(stalled);
    }
    json!({"agent_id":id,"role":"worker","streams":1,"unread":0,"status":status,
        "last_seen":"2027-01-01T23:55:00Z"})
}

fn snapshot(model: &mut Model, agents: &[Value]) {
    model
        .snapshot(
            json!({"broker_time":1_798_848_000_000_i64,"last_seq":0,"agents":agents,
            "leases":[],"messages":[]}),
        )
        .unwrap();
}

fn header(model: &Model) -> String {
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    terminal.draw(|frame| view::draw(frame, model)).unwrap();
    terminal.backend().buffer().content[..120]
        .iter()
        .map(|cell| cell.symbol())
        .collect()
}

#[test]
fn a_change_to_stalled_rings_once_and_a_stay_does_not_ring_again() {
    let mut model = Model::new("example/repo");
    snapshot(
        &mut model,
        &[agent("a1", Some(false)), agent("b1", Some(false))],
    );
    assert!(!header(&model).contains("bell"));
    snapshot(
        &mut model,
        &[agent("a1", Some(false)), agent("b1", Some(true))],
    );
    assert!(header(&model).contains("bell 1"));
    // The same agent stays stalled: the count does not grow.
    snapshot(
        &mut model,
        &[agent("a1", Some(false)), agent("b1", Some(true))],
    );
    assert!(header(&model).contains("bell 1"));
    // `n` goes to the agent and takes the alert; a stay does not ring again.
    model.key(KeyCode::Char('n')).unwrap();
    assert_eq!(model.agent(), "b1");
    assert!(!header(&model).contains("bell"));
    snapshot(
        &mut model,
        &[agent("a1", Some(false)), agent("b1", Some(true))],
    );
    assert!(!header(&model).contains("bell"));
    // It recovers and stalls again: that is a new change.
    snapshot(
        &mut model,
        &[agent("a1", Some(false)), agent("b1", Some(false))],
    );
    snapshot(
        &mut model,
        &[agent("a1", Some(false)), agent("b1", Some(true))],
    );
    assert!(header(&model).contains("bell 1"));
}

#[test]
fn an_agent_that_is_stalled_at_the_first_snapshot_does_not_ring() {
    let mut model = Model::new("example/repo");
    snapshot(&mut model, &[agent("a1", Some(true))]);
    assert!(!header(&model).contains("bell"));
}

#[test]
fn an_older_broker_without_stalled_never_rings() {
    let mut model = Model::new("example/repo");
    snapshot(&mut model, &[agent("a1", None)]);
    snapshot(&mut model, &[agent("a1", None)]);
    assert!(!header(&model).contains("bell"));
}

#[test]
fn a_recovered_agent_loses_its_alert() {
    let mut model = Model::new("example/repo");
    snapshot(&mut model, &[agent("a1", Some(false))]);
    snapshot(&mut model, &[agent("a1", Some(true))]);
    assert!(header(&model).contains("bell 1"));
    snapshot(&mut model, &[agent("a1", Some(false))]);
    assert!(!header(&model).contains("bell"));
}

#[test]
fn the_switch_turns_the_alert_off_and_console_toml_keeps_it() {
    let home = std::env::temp_dir().join(format!("coor-stalled-bell-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let mut model = Model::new("example/repo");
    // No setting in the file: the default is on, as the person bell.
    std::fs::write(home.join("console.toml"), "role = 0\n").unwrap();
    model.restore_filters(&home).unwrap();
    assert!(model.stalled_bell());
    std::fs::write(home.join("console.toml"), "stalled_bell = false\n").unwrap();
    model.restore_filters(&home).unwrap();
    assert!(!model.stalled_bell());
    snapshot(&mut model, &[agent("a1", Some(false))]);
    snapshot(&mut model, &[agent("a1", Some(true))]);
    assert!(!header(&model).contains("bell"));
    model.save_filters(&home).unwrap();
    let saved = std::fs::read_to_string(home.join("console.toml")).unwrap();
    assert!(saved.contains("stalled_bell = false"), "{saved}");
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn n_clears_the_fleet_filters_when_they_hide_the_stalled_agent() {
    let mut model = Model::new("example/repo");
    snapshot(
        &mut model,
        &[agent("a1", Some(false)), agent("b1", Some(false))],
    );
    snapshot(
        &mut model,
        &[agent("a1", Some(false)), agent("b1", Some(true))],
    );
    model.fleet_filter = "a1".into();
    model.role = 1;
    assert!(!model.agents().iter().any(|a| a["agent_id"] == "b1"));
    model.key(KeyCode::Char('n')).unwrap();
    assert!(model.fleet_filter.is_empty());
    assert_eq!(model.role, 0);
    assert_eq!(model.agent(), "b1");
    assert!(!header(&model).contains("bell"));
}

#[test]
fn n_clears_the_doing_and_outdated_filters_when_they_hide_the_stalled_agent() {
    let mut model = Model::new("example/repo");
    snapshot(
        &mut model,
        &[agent("a1", Some(false)), agent("b1", Some(false))],
    );
    snapshot(
        &mut model,
        &[agent("a1", Some(false)), agent("b1", Some(true))],
    );
    model.doing.filter = 1;
    model.outdated = true;
    assert!(!model.agents().iter().any(|a| a["agent_id"] == "b1"));
    model.key(KeyCode::Char('n')).unwrap();
    assert_eq!(model.doing.filter, 0);
    assert!(!model.outdated);
    assert_eq!(model.agent(), "b1");
    assert_eq!(model.stall_alerts(), 0);
}

#[test]
fn n_shows_a_stalled_service_agent_that_the_services_rule_hides() {
    let mut model = Model::new("example/repo");
    let mut watcher = agent("r1", Some(false));
    watcher["role"] = json!("reader");
    snapshot(&mut model, &[agent("a1", Some(false)), watcher.clone()]);
    watcher["status"]["stalled"] = json!(true);
    snapshot(&mut model, &[agent("a1", Some(false)), watcher]);
    assert!(!model.show_services);
    assert!(!model.agents().iter().any(|a| a["agent_id"] == "r1"));
    model.key(KeyCode::Char('n')).unwrap();
    assert!(model.show_services);
    assert_eq!(model.agent(), "r1");
    assert_eq!(model.stall_alerts(), 0);
}
