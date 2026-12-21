//! The checks of `coor monitor --release-on-hold` (NeoTech/agent-swarm#528, reviews of PR 536) against the local mock broker: only a hold from a typed command releases, a token that can force a release does not force one, a hold whose end is still in the replay or was deleted from the log releases nothing, a session that starts during the lease list keeps its leases, a text hold does not keep the status `stopped`, and a failed status set or clear is tried again; docs/protocol.md (sections 1, 5, 7 and 13).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::atomic::Ordering;

use common::monitor_hold::*;
use common::run::seqs_of;
use common::{wait_for, Broker, CHANNEL};

#[test]
fn a_text_hold_releases_nothing_also_with_the_agent_id_of_the_coordinator() {
    // A `sender` token can have the agent id of the holder of
    // coordinator:main; the broker refuses it a command, not a text.
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    let (out, diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    let seq = push(&broker, "lead", "all", "HOLD all");
    wait_for("the hold", || seqs_of(&out.text()).contains(&seq));
    let note = "coor monitor: HOLD all from lead is not a typed command, so the broker did not check its sender: no release";
    wait_for("the note", || diag.text().contains(note));
    more_heartbeats(&broker, 3);
    assert_eq!(keys(&broker), ALL_KEYS);
    assert!(deletes(&broker).is_empty(), "{:?}", deletes(&broker));
    assert_eq!(diag.text().matches(note).count(), 1, "{}", diag.text());
    // A typed command of the lead counts.
    push_command(&broker, "lead", "hold");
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
    push_command(&broker, "lead", "hold");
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
    push_command(&broker, "lead", "hold");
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
    let freeze = push_command(&broker, "lead", "freeze");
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
    assert!(deletes(&broker).is_empty(), "{:?}", deletes(&broker));
    assert_eq!(diag.text(), "");
}

#[test]
fn a_freeze_whose_unfreeze_left_the_log_while_the_stream_was_down_releases_nothing() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    // A session runs: the FREEZE releases nothing yet.
    let path = record(&home);
    std::fs::write(&path, home.join("session.log").to_string_lossy().as_bytes()).unwrap();
    let (out, diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    let freeze = push_command(&broker, "lead", "freeze");
    wait_for("the freeze", || seqs_of(&out.text()).contains(&freeze));
    // The UNFREEZE does not reach the monitor, and the broker deletes it
    // before the monitor connects again.
    let end = push(&broker, "lead", "all", "UNFREEZE");
    broker.state.hidden.lock().unwrap().insert(end);
    broker.state.first_kept.store(end + 1, Ordering::SeqCst);
    broker.drop_streams();
    wait_for("the new subscribe", || {
        broker.subscribes() == vec![0, freeze]
    });
    wait_for("the note", || {
        diag.text()
            .contains("dropped FREEZE from lead; no release until a new stop word")
    });
    let later = push(&broker, "a1", ME, "STATUS a newer message");
    wait_for("the newer message", || {
        seqs_of(&out.text()).contains(&later)
    });
    std::fs::remove_file(&path).unwrap();
    more_heartbeats(&broker, 3);
    assert_eq!(keys(&broker), ALL_KEYS);
    assert!(deletes(&broker).is_empty(), "{:?}", deletes(&broker));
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
    push_command(&broker, "lead", "hold");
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
    push_command(&broker, "lead", "hold");
    wait_for("the release", || keys(&broker) == LEFT);
    let stopped =
        serde_json::json!({"state": "stopped", "text": "HOLD all from lead; released 2 leases"});
    wait_for("the status", || statuses(&broker).contains(&stopped));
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

#[test]
fn a_text_freeze_of_a_different_agent_does_not_keep_the_status_stopped() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    let (_out, _diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    push_command(&broker, "lead", "hold");
    wait_for("the release", || keys(&broker) == LEFT);
    let stopped =
        serde_json::json!({"state": "stopped", "text": "HOLD all from lead; released 2 leases"});
    wait_for("the status", || statuses(&broker).contains(&stopped));
    push(&broker, "worker-2", "all", "FREEZE");
    let before = statuses(&broker).len();
    push(&broker, "lead", "all", "GO");
    wait_for("the cleared status", || {
        statuses(&broker)[before..].contains(&serde_json::json!({"cleared": true}))
    });
}

#[test]
fn a_text_freeze_after_a_typed_freeze_of_the_same_sender_still_releases() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    // A session keeps the leases until the monitor read the two messages.
    let path = record(&home);
    std::fs::write(&path, home.join("session.log").to_string_lossy().as_bytes()).unwrap();
    let (out, _diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    push_command(&broker, "lead", "freeze");
    let text = push(&broker, "lead", "all", "FREEZE");
    wait_for("the text", || seqs_of(&out.text()).contains(&text));
    std::fs::remove_file(&path).unwrap();
    wait_for("the release", || keys(&broker) == LEFT);
}

#[test]
fn a_stop_or_a_resume_of_a_different_sender_keeps_the_status_of_a_release() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    let (out, _diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    push_command(&broker, "lead", "hold");
    let stopped =
        serde_json::json!({"state": "stopped", "text": "HOLD all from lead; released 2 leases"});
    wait_for("the status", || statuses(&broker).contains(&stopped));
    let before = statuses(&broker).len();
    push_command(&broker, "boss", "resume");
    push(&broker, "worker-2", ME, "HOLD merges");
    let last = push(&broker, "worker-2", ME, "GO");
    wait_for("the messages", || seqs_of(&out.text()).contains(&last));
    more_heartbeats(&broker, 3);
    let after = statuses(&broker)[before..].to_vec();
    assert!(after.is_empty(), "{after:?}");
    // The resume of the sender ends the hold and clears the status.
    push_command(&broker, "lead", "resume");
    wait_for("the cleared status", || {
        statuses(&broker)[before..].contains(&serde_json::json!({"cleared": true}))
    });
}

#[test]
fn the_status_of_a_release_names_the_typed_hold_that_is_still_in_force() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    let (_out, _diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    push_command(&broker, "lead", "hold");
    let first =
        serde_json::json!({"state": "stopped", "text": "HOLD all from lead; released 2 leases"});
    wait_for("the status", || statuses(&broker).contains(&first));
    push_command(&broker, "boss", "freeze");
    push_command(&broker, "lead", "go");
    let second =
        serde_json::json!({"state": "stopped", "text": "FREEZE from boss; released 2 leases"});
    wait_for("the new label", || statuses(&broker).contains(&second));
    assert!(!statuses(&broker).contains(&serde_json::json!({"cleared": true})));
}

#[test]
fn a_failed_status_set_after_a_release_is_sent_again() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    // A session runs while the HOLD arrives, so its own status call comes first.
    let path = record(&home);
    std::fs::write(&path, home.join("session.log").to_string_lossy().as_bytes()).unwrap();
    let (_out, diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    push_command(&broker, "lead", "hold");
    let signal = serde_json::json!({"state": "stopped", "text": "HOLD from lead"});
    wait_for("the status of the command", || {
        statuses(&broker).contains(&signal)
    });
    // The session ends; the status after the release fails one time.
    *broker.state.fail_status.lock().unwrap() = 1;
    std::fs::remove_file(&path).unwrap();
    wait_for("the release", || keys(&broker) == LEFT);
    wait_for("the note of the failed status", || {
        diag.text()
            .contains("coor monitor: could not set the status stopped (HOLD all from lead; released 2 leases)")
    });
    let stopped =
        serde_json::json!({"state": "stopped", "text": "HOLD all from lead; released 2 leases"});
    wait_for("the status sent again", || {
        statuses(&broker).contains(&stopped)
    });
}

#[test]
fn a_typed_hold_that_ends_while_the_replay_is_not_read_clears_the_status_stopped() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    let (_out, _diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    // A typed HOLD whose 4 hours end 3 seconds after now.
    let ts = jiff::Timestamp::now() - jiff::SignedDuration::from_secs(4 * 3600 - 3);
    broker.push_raw(serde_json::json!({
        "v": 1, "channel": CHANNEL, "ts": ts.to_string(), "kind": "command",
        "from": "lead", "to": "all", "body": "hold", "command": {"cmd": "hold", "args": []}
    }));
    wait_for("the release", || keys(&broker) == LEFT);
    let stopped =
        serde_json::json!({"state": "stopped", "text": "HOLD all from lead; released 2 leases"});
    wait_for("the status", || statuses(&broker).contains(&stopped));
    // A text HOLD of a different agent stays in force, and the replay of
    // the next connection never ends: one of its messages is not sent.
    push(&broker, "worker-2", "all", "HOLD all");
    let late = push(&broker, "a1", ME, "STATUS late");
    broker.state.hidden.lock().unwrap().insert(late);
    broker.drop_streams();
    wait_for("the new subscribe", || broker.subscribes().len() == 2);
    let before = statuses(&broker).len();
    wait_for("the cleared status", || {
        statuses(&broker)[before..].contains(&serde_json::json!({"cleared": true}))
    });
}

#[test]
fn a_status_that_failed_after_a_release_is_sent_also_when_the_lease_list_fails() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    let path = record(&home);
    std::fs::write(&path, home.join("session.log").to_string_lossy().as_bytes()).unwrap();
    let (_out, diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    push_command(&broker, "lead", "hold");
    let signal = serde_json::json!({"state": "stopped", "text": "HOLD from lead"});
    wait_for("the status of the command", || {
        statuses(&broker).contains(&signal)
    });
    // At the list of the release: the status of this heartbeat fails, and
    // each later lease list fails.
    let state = std::sync::Arc::clone(&broker.state);
    *broker.state.leases.on_list.lock().unwrap() = Some(Box::new(move || {
        *state.fail_status.lock().unwrap() = 1;
        state.leases.refuse_lists.store(true, Ordering::SeqCst);
    }));
    std::fs::remove_file(&path).unwrap();
    wait_for("the release", || keys(&broker) == LEFT);
    wait_for("the note of the failed list", || {
        diag.text()
            .contains("could not list the leases to release them")
    });
    let stopped =
        serde_json::json!({"state": "stopped", "text": "HOLD all from lead; released 2 leases"});
    wait_for("the status sent again", || {
        statuses(&broker).contains(&stopped)
    });
}
