//! The release of one exact lease (NeoTech/agent-swarm#566) against the local mock broker: `coor monitor --release-on-hold` names the `lease_id` that it read, a newer lease of the key stays, and a broker of an older version still gets a release; docs/protocol.md (section 7).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::atomic::Ordering;

use common::monitor_hold::*;
use common::{wait_for, Broker, CHANNEL};
use serde_json::{json, Value};

fn lease(holder: &str, id: &str) -> Value {
    json!({"key": "issue:7", "kind": "work", "holder": holder, "lease_id": id})
}

/// The settings folder of an agent that has one work lease.
fn held(broker: &Broker) -> std::path::PathBuf {
    let home = broker.agent_home(ME);
    let mut table = broker.state.leases.table.lock().unwrap();
    table.insert("issue:7".into(), lease(ME, "first-lease-0001"));
    home
}

#[test]
fn a_hold_release_names_the_lease_that_it_read() {
    let broker = Broker::start();
    let home = held(&broker);
    let (_out, _diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    push_command(&broker, "lead", "hold");
    wait_for("the release", || keys(&broker).is_empty());
    assert_eq!(
        deletes(&broker),
        [format!(
            "DELETE /v1/channels/{CHANNEL}/leases/issue%3A7?reason=hold&lease_id=first-lease-0001 HTTP/1.1"
        )]
    );
}

#[test]
fn an_older_broker_gets_a_release_by_key_after_a_new_read() {
    let broker = Broker::start();
    broker
        .state
        .leases
        .no_lease_id
        .store(true, Ordering::SeqCst);
    let home = held(&broker);
    let (_out, _diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    push_command(&broker, "lead", "hold");
    wait_for("the release", || keys(&broker).is_empty());
    let calls = lease_calls(&broker);
    let first = calls.iter().position(|c| c.starts_with("DELETE")).unwrap();
    assert_eq!(
        calls[first..first + 3],
        [
            "DELETE /leases/issue%3A7",
            "GET /leases",
            "DELETE /leases/issue%3A7"
        ]
    );
    assert!(deletes(&broker)[1].contains("issue%3A7?reason=hold HTTP"));
}

#[test]
fn an_older_broker_gets_no_release_when_a_newer_lease_has_the_key() {
    let broker = Broker::start();
    broker
        .state
        .leases
        .no_lease_id
        .store(true, Ordering::SeqCst);
    let home = held(&broker);
    let (_out, diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    // The first list still shows the old lease; the read after the refusal shows the new one.
    let state = broker.state.clone();
    *broker.state.leases.on_list.lock().unwrap() = Some(Box::new(move || {
        let again = state.clone();
        *state.leases.on_list.lock().unwrap() = Some(Box::new(move || {
            let mut table = again.leases.table.lock().unwrap();
            table.insert("issue:7".into(), lease("other-agent", "second-lease-002"));
        }));
    }));
    push_command(&broker, "lead", "hold");
    wait_for("the note", || {
        diag.text()
            .contains("could not release the lease issue:7: ")
    });
    more_heartbeats(&broker, 2);
    assert_eq!(keys(&broker), ["issue:7"]);
    assert_eq!(deletes(&broker).len(), 1, "{:?}", deletes(&broker));
}
