//! Console input regression tests from docs/console.md.
use super::*;
#[test]
fn services_are_hidden_until_enabled_and_aliases_keep_agent_ids() {
    let mut m = Model::new("example/repo");
    m.snapshot(serde_json::json!({"agents":[
            {"agent_id":"reader","role":"reader"}, {"agent_id":"gh-123.session","role":"worker"},
            {"agent_id":"admin","role":"admin"}, {"agent_id":"owner","role":"channel-admin"}
        ],"aliases":[{"agent_id":"gh-123","name":"Pilot"}],"last_seq":0,"messages":[]}))
        .unwrap();
    assert_eq!(m.agents().len(), 2);
    assert_eq!(m.agent(), "gh-123.session");
    assert_eq!(m.display(m.agent()), "Pilot (session)");
    m.key(KeyCode::Char('s')).unwrap();
    assert_eq!(m.agents().len(), 4);
    m.key(KeyCode::Char('s')).unwrap();
    assert_eq!(m.agents().len(), 2);
}
#[test]
fn agents_with_ended_tokens_are_hidden() {
    let mut m = Model::new("example/repo");
    m.snapshot(serde_json::json!({"agents":[
            {"agent_id":"live","role":"worker","token_state":"live"},
            {"agent_id":"fleet-dude","role":"worker","token_state":"ended"},
            {"agent_id":"broker","role":"worker","token_state":"none"}
        ],"last_seq":0,"messages":[]}))
        .unwrap();
    let ids: Vec<_> = m
        .agents()
        .iter()
        .map(|a| a["agent_id"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(ids, ["live", "broker"]);
    // Issue #162: R shows the retired agents, and a second R hides them again.
    let targets = |m: &Model| {
        m.targets()
            .into_iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>()
    };
    assert_eq!(targets(&m), ["all", "live", "broker"]);
    m.key(KeyCode::Char('R')).unwrap();
    assert_eq!(m.agents().len(), 3);
    assert_eq!(m.agents()[1]["agent_id"], "fleet-dude");
    assert_eq!(targets(&m), ["all", "live", "fleet-dude", "broker"]);
    m.key(KeyCode::Char('R')).unwrap();
    assert_eq!(m.agents().len(), 2);
}
#[test]
fn broadcast_needs_confirmation_and_retry_keeps_nonce_and_body() {
    let mut m = Model::new("example/repo");
    m.target = "all".into();
    m.body = "check status".into();
    m.mode = Mode::Compose;
    assert!(m.key(KeyCode::Enter).unwrap().is_none());
    assert!(m.mode == Mode::Confirm);
    assert!(m.key(KeyCode::Char('n')).unwrap().is_none());
    m.key(KeyCode::Enter).unwrap();
    let sent = m.key(KeyCode::Char('y')).unwrap().unwrap();
    m.sent(Err(CoorError::Transport("test outage".into())));
    m.key(KeyCode::Char('x')).unwrap();
    assert_eq!(m.body, "check status");
    m.key(KeyCode::Enter).unwrap();
    let retried = m.key(KeyCode::Char('y')).unwrap().unwrap();
    assert_eq!(sent.nonce, retried.nonce);
}
#[test]
fn rejects_invalid_snapshots_and_filters_by_selected_agent_and_search() {
    let mut m = Model::new("example/repo");
    assert!(m.snapshot(serde_json::json!({"messages":[]})).is_err());
    m.snapshot(serde_json::json!({"agents":[{"agent_id":"one"}],"last_seq":2,"messages":[
            {"v":1,"seq":1,"channel":"example/repo","kind":"msg","ts":"time","from":"one","to":"all","body":"hello"},
            {"v":1,"seq":2,"channel":"example/repo","kind":"msg","ts":"time","from":"two","to":"all","body":"other"}
        ]})).unwrap();
    m.filter_agent = true;
    assert_eq!(m.visible().len(), 1);
    m.search = "absent".into();
    assert!(m.visible().is_empty());
}
