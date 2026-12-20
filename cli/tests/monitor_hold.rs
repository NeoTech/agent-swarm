//! `coor monitor --release-on-hold` of NeoTech/agent-swarm#528 against the local mock broker: a held agent with no session watch record releases its work leases and build slots before the heartbeat renews them, and a session keeps them; routes of docs/protocol.md (sections 7, 8 and 26).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use common::monitor_hold::*;
use common::run::{coor, seqs_of};
use common::{wait_for, Broker, CHANNEL};
use serde_json::json;

#[test]
fn a_held_agent_with_no_session_releases_its_work_leases_and_build_slots_only() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    let (out, diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    // A HOLD that does not stop the agent releases nothing.
    let seq = push(&broker, "lead", ME, "HOLD merges: main is red");
    wait_for("the scoped hold", || seqs_of(&out.text()) == vec![seq]);
    more_heartbeats(&broker, 3);
    assert_eq!(keys(&broker), ALL_KEYS);
    push_command(&broker, "lead", "hold");
    wait_for("the release", || keys(&broker) == LEFT);
    let lines = broker.state.request_lines.lock().unwrap().clone();
    for key in ["issue%3A7", "file%3Abuild%2Fx%2F1"] {
        let line = format!("DELETE /v1/channels/{CHANNEL}/leases/{key}?reason=hold HTTP/1.1");
        assert!(lines.contains(&line), "no '{line}' in {lines:?}");
    }
    assert_eq!(
        lease_calls(&broker)
            .iter()
            .filter(|call| call.starts_with("DELETE"))
            .count(),
        2,
        "{:?}",
        lease_calls(&broker)
    );
    let stopped = json!({"state": "stopped", "text": "HOLD all from lead; released 2 leases"});
    wait_for("the status", || statuses(&broker).contains(&stopped));
    // The notes come after the answer of the status call: wait for them.
    wait_for("the note of the release", || {
        diag.text()
            .contains("coor monitor: released the lease issue:7: HOLD all from lead, no session")
    });
    assert!(!diag.text().contains(broker.token()));
    // GO ends the hold: the status of the release does not stay.
    let before = statuses(&broker).len();
    push(&broker, "lead", "all", "GO");
    wait_for("the cleared status", || {
        statuses(&broker)[before..].contains(&json!({"cleared": true}))
    });
    assert_eq!(keys(&broker), LEFT);
}

#[test]
fn a_session_watch_record_keeps_the_leases_until_the_session_ends() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    // The outside loop made this record with `coor status set session --watch <file>`.
    let record = record(&home);
    std::fs::write(
        &record,
        home.join("session.log").to_string_lossy().as_bytes(),
    )
    .unwrap();
    let (out, _diag) = start(&home, true, Duration::from_millis(100));
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    // A typed command: the broker checked that its sender may send one, so
    // `boss` needs no `coordinator:main`.
    let seq = broker.push_raw(json!({
        "v": 1, "channel": CHANNEL, "ts": "2099-01-01T00:00:00.000Z", "kind": "command",
        "from": "boss", "to": "all", "body": "freeze", "command": {"cmd": "freeze", "args": []}
    }));
    wait_for("the freeze", || seqs_of(&out.text()) == vec![seq]);
    let beats = broker.state.heartbeats.load(Ordering::SeqCst);
    wait_for("three more heartbeats", || {
        broker.state.heartbeats.load(Ordering::SeqCst) >= beats + 3
    });
    assert_eq!(keys(&broker), ALL_KEYS, "the session keeps its leases");
    assert!(
        lease_calls(&broker).is_empty(),
        "{:?}",
        lease_calls(&broker)
    );
    // The session ends: the next heartbeat releases what it left.
    std::fs::remove_file(&record).unwrap();
    wait_for("the release", || keys(&broker) == LEFT);
    let stopped = json!({"state": "stopped", "text": "FREEZE from boss; released 2 leases"});
    wait_for("the status", || statuses(&broker).contains(&stopped));
    // A later heartbeat finds nothing to release and sends no second status.
    let beats = broker.state.heartbeats.load(Ordering::SeqCst);
    wait_for("two more heartbeats", || {
        broker.state.heartbeats.load(Ordering::SeqCst) >= beats + 2
    });
    let count = statuses(&broker)
        .iter()
        .filter(|status| **status == stopped)
        .count();
    assert_eq!(count, 1, "{:?}", statuses(&broker));
}

#[test]
fn a_lost_answer_of_the_lease_list_is_tried_one_more_time() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    let (_out, diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    broker.state.leases.drop_answers.store(1, Ordering::SeqCst);
    push_command(&broker, "lead", "hold");
    wait_for("the release", || keys(&broker) == LEFT);
    // The same heartbeat listed the leases two times: no note, and no wait for the next heartbeat.
    let calls = lease_calls(&broker);
    assert_eq!(&calls[..2], ["GET /leases", "GET /leases"], "{calls:?}");
    assert!(!diag.text().contains("could not list"), "{}", diag.text());
}

#[test]
fn a_lease_list_that_fails_two_times_is_one_note_and_the_monitor_continues() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    let (out, diag) = start(&home, true, BEAT);
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    broker.state.leases.drop_answers.store(2, Ordering::SeqCst);
    push_command(&broker, "lead", "hold");
    wait_for("the note", || {
        diag.text().contains(
            "coor monitor: could not list the leases to release them (HOLD all from lead)",
        )
    });
    // The monitor still reads, and the next heartbeat releases the leases.
    let seq = push(&broker, "a1", ME, "STATUS after the failed list");
    wait_for("the next message", || seqs_of(&out.text()).contains(&seq));
    wait_for("the release", || keys(&broker) == LEFT);
    assert_eq!(diag.text().matches("could not list").count(), 1);
}

#[test]
fn a_replayed_hold_whose_go_follows_releases_nothing() {
    // The monitor was down while the lead sent HOLD all and then GO. At the
    // start it replays the two messages. No hold is in force after the
    // replay, so no lease may go: only a heartbeat releases, not a message.
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    push_command(&broker, "lead", "hold");
    push_command(&broker, "lead", "freeze");
    push(&broker, "lead", "all", "GO");
    let last = push(&broker, "lead", "all", "UNFREEZE");
    let (out, diag) = start_from(&home, true, BEAT, Some(0));
    wait_for("the replay", || seqs_of(&out.text()).contains(&last));
    more_heartbeats(&broker, 3);
    assert_eq!(keys(&broker), ALL_KEYS);
    assert!(
        lease_calls(&broker).is_empty(),
        "{:?}",
        lease_calls(&broker)
    );
    // The typed commands set their own status at the message; no release status comes.
    let released = statuses(&broker)
        .iter()
        .any(|status| status.to_string().contains("released"));
    assert!(!released, "{:?}", statuses(&broker));
    assert_eq!(diag.text(), "");
}

#[test]
fn without_the_flag_a_hold_releases_nothing() {
    let broker = Broker::start();
    let home = broker.agent_home(ME);
    seed(&broker);
    let (out, diag) = start(&home, false, Duration::from_millis(100));
    wait_for("the subscribe", || broker.subscribes() == vec![0]);
    let seq = push(&broker, "lead", "all", "HOLD all");
    wait_for("the hold", || seqs_of(&out.text()) == vec![seq]);
    let beats = broker.state.heartbeats.load(Ordering::SeqCst);
    wait_for("three more heartbeats", || {
        broker.state.heartbeats.load(Ordering::SeqCst) >= beats + 3
    });
    assert_eq!(keys(&broker), ALL_KEYS);
    assert!(lease_calls(&broker).is_empty());
    assert!(statuses(&broker).is_empty(), "{:?}", statuses(&broker));
    assert_eq!(diag.text(), "");
}

#[test]
fn the_flag_needs_an_agent_id_and_takes_no_value() {
    let broker = Broker::start();
    let home = broker.home(ME);
    let config = home.join("config.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    let text: String = text
        .lines()
        .filter(|line| !line.starts_with("agent_id"))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&config, text).unwrap();
    let run = coor(&home, &["monitor", "--release-on-hold", "--once"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(
        run.stderr.contains("--release-on-hold needs an agent id"),
        "{}",
        run.stderr
    );
    let run = coor(&home, &["monitor", "--release-on-hold=yes"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    let help = coor(&home, &["monitor", "--help"]);
    assert!(help.stdout.contains("--release-on-hold"), "{}", help.stdout);
}
