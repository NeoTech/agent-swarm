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
