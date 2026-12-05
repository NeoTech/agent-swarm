//! Console input regression tests from docs/console.md.
use super::*;
use crossterm::event::KeyCode;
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
// Issue #238: gone agents leave the fleet list and the To picker until g shows them.
#[test]
fn gone_agents_are_hidden_until_g_shows_them() {
    let mut m = Model::new("example/repo");
    m.snapshot(serde_json::json!({"agents":[
            {"agent_id":"live","role":"worker","live_state":"live","streams":1},
            {"agent_id":"idle","role":"worker","live_state":"idle","streams":1},
            {"agent_id":"gone","role":"worker","live_state":"gone","streams":0},
            {"agent_id":"holder","role":"worker","live_state":"gone","streams":0},
            {"agent_id":"legacy","role":"worker","connected":false},
            {"agent_id":"unknown","role":"worker"},
            {"agent_id":"retired","role":"worker","live_state":"gone","token_state":"ended"}
        ],"leases":[{"key":"issue:9","holder":"holder","expires_ms":2000}],
        "broker_time":1000,"last_seq":0,"messages":[]}))
        .unwrap();
    let ids = |m: &Model| {
        m.agents()
            .iter()
            .map(|a| a["agent_id"].as_str().unwrap_or("").to_owned())
            .collect::<Vec<_>>()
    };
    let targets = |m: &Model| {
        m.targets()
            .into_iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>()
    };
    // A gone agent with a live lease stays; a retired agent counts as retired, not as gone.
    assert_eq!(ids(&m), ["live", "idle", "holder", "unknown"]);
    assert_eq!(targets(&m), ["all", "live", "idle", "holder", "unknown"]);
    assert_eq!(m.gone_count(), 2);
    m.key(KeyCode::Char('g')).unwrap();
    assert_eq!(
        ids(&m),
        ["live", "idle", "gone", "holder", "legacy", "unknown"]
    );
    assert!(targets(&m).contains(&"gone".to_owned()));
    m.key(KeyCode::Char('R')).unwrap();
    assert_eq!(ids(&m).len(), 7);
    // R alone still shows the retired agent, which is always gone; it is not in the gone count.
    m.key(KeyCode::Char('g')).unwrap();
    assert_eq!(ids(&m), ["live", "idle", "holder", "unknown", "retired"]);
    assert!(targets(&m).contains(&"retired".to_owned()));
    assert_eq!(m.gone_count(), 2);
    m.key(KeyCode::Char('R')).unwrap();
    assert_eq!(ids(&m), ["live", "idle", "holder", "unknown"]);
}
// Review of PR #250: a retired agent of a current broker (live_state "gone") or an older broker
// (connected false) shows with R alone, the same as a retired agent with no live field.
#[test]
fn r_alone_shows_retired_agents_of_every_broker() {
    let mut m = Model::new("example/repo");
    m.snapshot(serde_json::json!({"agents":[
            {"agent_id":"now","role":"worker","live_state":"gone","streams":0,"token_state":"ended"},
            {"agent_id":"old","role":"worker","connected":false,"token_state":"ended"},
            {"agent_id":"plain","role":"worker","token_state":"ended"}
        ],"last_seq":0,"messages":[]}))
        .unwrap();
    assert!(m.agents().is_empty());
    assert_eq!(m.gone_count(), 0);
    m.key(KeyCode::Char('R')).unwrap();
    assert_eq!(m.agents().len(), 3);
    assert_eq!(m.targets().len(), 4);
    assert_eq!(m.gone_count(), 0);
}
