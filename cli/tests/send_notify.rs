//! `coor send --notify` against the local mock broker: the flag on the wire, its outbox retry and the retry-key check; NeoTech/agent-swarm#228 and docs/protocol.md (sections 4, 6 and 23).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::run::coor;
use common::Broker;
use serde_json::Value;

#[test]
fn notify_sends_the_flag_and_a_plain_send_does_not() {
    let broker = Broker::start();
    let home = broker.home("fleet-m5");
    let run = coor(
        &home,
        &["send", "--notify", "--to", "all", "release", "is", "out"],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let stored: Value = serde_json::from_str(run.stdout.trim()).unwrap();
    assert_eq!(stored["notify"], true);
    let plain = coor(&home, &["send", "plain"]);
    assert_eq!(plain.code, Some(0), "{}", plain.stderr);
    let posts = broker.state.posts.lock().unwrap().clone();
    assert_eq!(posts[0]["notify"], true);
    assert_eq!(posts[0]["kind"], "msg");
    assert_eq!(posts[0]["body"], "release is out");
    assert_eq!(posts[0].as_object().unwrap().len(), 5);
    assert!(
        posts[1].get("notify").is_none(),
        "an older broker refuses an unknown field"
    );
}

#[test]
fn a_lost_answer_of_a_notify_send_is_retried_with_the_flag() {
    let broker = Broker::start();
    broker
        .state
        .drop_posts
        .store(1, std::sync::atomic::Ordering::SeqCst);
    let home = broker.home("fleet-m5");
    let run = coor(&home, &["send", "--notify", "release is out"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let posts = broker.state.posts.lock().unwrap().clone();
    assert_eq!(posts.len(), 2, "one retry");
    assert_eq!(posts[0]["nonce"], posts[1]["nonce"]);
    assert_eq!(posts[1]["notify"], true);
    assert_eq!(broker.state.log.lock().unwrap().len(), 1);
}

#[test]
fn a_retry_key_of_a_plain_message_with_notify_is_not_a_silent_success() {
    let broker = Broker::start();
    let home = broker.home("fleet-m5");
    let first = coor(&home, &["send", "--nonce", "notify-key-01", "hello"]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    let again = coor(
        &home,
        &["send", "--notify", "--nonce", "notify-key-01", "hello"],
    );
    assert_eq!(again.code, Some(2), "{}", again.stderr);
    assert!(
        again
            .stderr
            .contains("a different message with this --nonce"),
        "{}",
        again.stderr
    );
    assert_eq!(broker.state.log.lock().unwrap().len(), 1);
}
