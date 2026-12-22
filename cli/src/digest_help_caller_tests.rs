//! Unit tests of the caller of `coor digest --help-wanted --take` (NeoTech/agent-swarm#562).

use serde_json::json;

use super::*;

fn text(value: &str) -> Option<String> {
    Some(value.to_string())
}

#[test]
fn a_known_caller_needs_no_identity_call() {
    for (agent, account) in [
        (text("uma-agy"), None),
        (None, text("mkinney")),
        (text("uma-agy"), text("mkinney")),
    ] {
        let caller = take_caller(agent.clone(), account.clone(), || {
            panic!("the identity route is not needed")
        })
        .expect("caller");
        assert_eq!(caller, CallerIdentity { agent, account });
    }
}

#[test]
fn an_unknown_caller_is_the_agent_of_the_token() {
    let caller = take_caller(None, None, || {
        Ok(json!({"role": "worker", "agent": "uma-agy"}))
    })
    .expect("caller");
    assert_eq!(caller.agent.as_deref(), Some("uma-agy"));
    assert_eq!(caller.account, None);
}

#[test]
fn an_identity_with_no_valid_agent_id_is_refused() {
    for answer in [
        json!({"role": "worker"}),
        json!({"role": "worker", "agent": ""}),
        json!({"role": "worker", "agent": "bad space"}),
        json!({"role": "worker", "agent": 7}),
        json!([]),
    ] {
        let err = take_caller(None, None, || Ok(answer.clone())).expect_err("refused");
        assert!(matches!(err, CoorError::Config(_)), "{answer}: {err}");
        assert!(err.to_string().contains("--agent <id>"), "{err}");
    }
    let failed = take_caller(None, None, || Err(CoorError::Transport("down".into())));
    assert!(matches!(failed, Err(CoorError::Transport(_))));
}
