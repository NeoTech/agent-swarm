//! The checks of `coor monitor --release-on-hold` (NeoTech/agent-swarm#528, review of PR 536) against the local mock broker: only a hold from a typed command or from the holder of `coordinator:main` releases, a token that can force a release does not force one, a hold whose end is still in the replay releases nothing, a session that starts during the lease list keeps its leases, and a failed clear of the status `stopped` is tried again; docs/protocol.md (sections 1, 5, 7 and 13).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::monitor_hold::*;
use common::run::seqs_of;
use common::{wait_for, Broker, CHANNEL};

#[test]
fn a_text_hold_of_a_sender_that_does_not_hold_coordinator_main_releases_nothing() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    let (out, diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    let seq = push(&broker, "stranger", "all", "HOLD all");
    wait_for("the hold", || seqs_of(&out.text()).contains(&seq));
    let note = "coor monitor: HOLD all from stranger is not a typed command and its sender does not hold coordinator:main: no release";
    wait_for("the note", || diag.text().contains(note));
    more_heartbeats(&broker, 3);
    assert_eq!(keys(&broker), ALL_KEYS);
    assert!(deletes(&broker).is_empty(), "{:?}", deletes(&broker));
    assert_eq!(diag.text().matches(note).count(), 1, "{}", diag.text());
    // The lead holds coordinator:main: its text HOLD counts.
    push(&broker, "lead", "all", "HOLD all");
    wait_for("the release", || keys(&broker) == LEFT);
}

#[test]
fn a_coordinator_token_sends_no_reason_so_the_broker_cannot_force_a_release() {
    let broker = Broker::start();
    *broker.state.identity_role.lock().unwrap() = Some("coordinator");
    let home = broker.agent_home(ME);
    seed(&broker);
    let (_out, _diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    push(&broker, "lead", "all", "HOLD all");
    wait_for("the release", || keys(&broker) == LEFT);
    let mut lines = deletes(&broker);
    lines.sort();
    let expected: Vec<String> = ["file%3Abuild%2Fx%2F1", "issue%3A7"]
        .iter()
        .map(|key| format!("DELETE /v1/channels/{CHANNEL}/leases/{key} HTTP/1.1"))
        .collect();
    assert_eq!(lines, expected);
}

#[test]
fn an_admin_token_releases_nothing() {
    let broker = Broker::start();
    *broker.state.identity_role.lock().unwrap() = Some("admin");
    let home = broker.agent_home(ME);
    seed(&broker);
    let (_out, diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    push(&broker, "lead", "all", "HOLD all");
    wait_for("the note", || {
        diag.text()
            .contains("coor monitor: the token has the role admin, which can release the lease of a different agent: no release (HOLD all from lead)")
    });
    more_heartbeats(&broker, 3);
    assert_eq!(keys(&broker), ALL_KEYS);
    assert!(deletes(&broker).is_empty(), "{:?}", deletes(&broker));
}

#[test]
fn a_hold_whose_end_is_still_in_the_replay_releases_nothing() {
    // FREEZE and UNFREEZE are in the log, but the replay of the UNFREEZE is
    // slow: heartbeats come between the two. The `subscribed` frame names the
    // last message, so the monitor waits for it.
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    let freeze = push(&broker, "lead", "all", "FREEZE");
    let end = push(&broker, "lead", "all", "UNFREEZE");
    broker.state.hidden.lock().unwrap().insert(end);
    let (out, diag) = start_from(&home, true, BEAT, Some(0));
    wait_for("the freeze", || seqs_of(&out.text()).contains(&freeze));
    more_heartbeats(&broker, 3);
    assert_eq!(keys(&broker), ALL_KEYS);
    assert!(deletes(&broker).is_empty(), "{:?}", deletes(&broker));
    broker.state.hidden.lock().unwrap().remove(&end);
    wait_for("the end of the replay", || {
        seqs_of(&out.text()).contains(&end)
    });
    more_heartbeats(&broker, 3);
    assert_eq!(keys(&broker), ALL_KEYS);
    assert!(statuses(&broker).is_empty(), "{:?}", statuses(&broker));
    assert_eq!(diag.text(), "");
}

#[test]
fn a_session_that_starts_while_the_leases_are_listed_keeps_its_leases() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    // The outside loop starts a session while the GET of the lease list runs.
    let path = record(&home);
    let log = home.join("session.log");
    *broker.state.leases.on_list.lock().unwrap() = Some(Box::new(move || {
        std::fs::write(&path, log.to_string_lossy().as_bytes()).unwrap();
    }));
    let (_out, _diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    push(&broker, "lead", "all", "HOLD all");
    wait_for("the lease list", || {
        lease_calls(&broker).contains(&"GET /leases".to_string())
    });
    more_heartbeats(&broker, 3);
    assert_eq!(keys(&broker), ALL_KEYS);
    assert!(deletes(&broker).is_empty(), "{:?}", deletes(&broker));
}

#[test]
fn a_failed_clear_of_the_status_stopped_is_tried_again() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    let (_out, diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    push(&broker, "lead", "all", "HOLD all");
    wait_for("the release", || keys(&broker) == LEFT);
    wait_for("the status", || !statuses(&broker).is_empty());
    // The first clear after GO fails: the next heartbeat tries it again.
    *broker.state.fail_status.lock().unwrap() = 1;
    push(&broker, "lead", "all", "GO");
    wait_for("the note of the failed clear", || {
        diag.text()
            .contains("coor monitor: could not clear the status stopped")
    });
    wait_for("the cleared status", || {
        statuses(&broker).contains(&serde_json::json!({"cleared": true}))
    });
}
