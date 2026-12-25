//! The output of the commands shows a control character as text (NeoTech/agent-swarm#657): the coor binary against loopback mocks (RFC 9110, RFC 6455), and the JSON value of a message stays the same.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::routes::{health, home, run, Mock};
use common::run::{coor, write_credentials};
use common::{Broker, CHANNEL};
use coor::shown::is_hidden;
use serde_json::{json, Value};

const OTHER: &str = "example/other";
const ODD: &str = "a\u{1b}[1m\u{9b}31m\u{9d}0;t\u{9c}\u{7f}\u{85}\u{2028}\u{202e}z";

/// The text has no character that a terminal obeys.
fn plain(what: &str, text: &str) {
    assert!(!text.contains(is_hidden), "{what}: {text:?}");
}

fn body_of(line: &str) -> Value {
    serde_json::from_str::<Value>(line).unwrap()["body"].clone()
}

#[test]
fn monitor_shows_the_characters_and_keeps_the_value() {
    let broker = Broker::start();
    let home = broker.home("reader-one");
    broker.push("sender-one", "reader-one", ODD);
    let got = coor(&home, &["monitor", "--once", "--from", "0"]);
    assert_eq!(got.code, Some(0), "{}", got.stderr);
    plain("monitor", &got.stdout);
    assert_eq!(got.stdout.lines().count(), 1);
    assert_eq!(body_of(&got.stdout), ODD);
    let filter = ["monitor", "--once", "--from", "0", "--jq", "{body}"];
    let jq = coor(&home, &filter);
    plain("monitor --jq", &jq.stdout);
    assert_eq!(body_of(&jq.stdout), ODD);
}

#[test]
fn a_monitor_of_two_channels_shows_the_characters() {
    let broker = Broker::start();
    let other = broker.add_channel(OTHER);
    let home = broker.home("reader-one");
    let tokens = format!(
        "[tokens]\n\"{CHANNEL}\" = \"{}\"\n\"{OTHER}\" = \"{}\"\n",
        broker.token(),
        other.token()
    );
    write_credentials(&home, &tokens, 0o600);
    broker.push("sender-one", "reader-one", ODD);
    let mut args = vec!["monitor", "--once", "--from", "0"];
    args.extend(["--channel", CHANNEL, "--channel", OTHER]);
    let got = coor(&home, &args);
    assert_eq!(got.code, Some(0), "{}", got.stderr);
    plain("two channels", &got.stdout);
    assert_eq!(body_of(&got.stdout), ODD);
}

#[test]
fn inbox_shows_the_characters_and_keeps_the_value() {
    let message = json!({"v": 1, "seq": 1, "ts": "2026-12-25T00:00:00.000Z", "channel": CHANNEL,
        "from": "sender-one", "to": "m5-scout-3", "kind": "msg", "body": ODD});
    let page = json!({"messages": [message], "through": 1, "gap": ODD});
    let mock = Mock::start(vec![health(), ("/inbox", page)]);
    let broker = Broker::start();
    let home = home(&broker);
    let got = run(&home, &mock, &["inbox"]);
    assert_eq!(got.code, Some(0), "{}", got.stderr);
    plain("inbox", &got.stdout);
    assert_eq!(body_of(got.stdout.lines().last().unwrap()), ODD);
    let jq = run(&home, &mock, &["inbox", "--jq", ".seq"]);
    plain("the gap line", &jq.stderr);
    assert!(jq.stderr.contains("inbox_gap"), "{}", jq.stderr);
}

#[test]
fn status_and_update_order_show_an_answer_of_the_broker_as_text() {
    let mock = Mock::start(vec![
        health(),
        ("/status", json!({"status": {"state": ODD}})),
    ]);
    let broker = Broker::start();
    let home = home(&broker);
    let set = run(&home, &mock, &["status", "set", "ready"]);
    assert_eq!(set.code, Some(0), "{}", set.stderr);
    plain("status set", &set.stdout);
    assert!(set.stdout.contains("\\u001b[1m"), "{}", set.stdout);

    let order = json!({"v": 1, "seq": 1, "ts": "2026-12-25T00:00:00.000Z", "channel": CHANNEL,
        "from": ODD, "to": "all", "kind": "command", "body": "UPDATE all", "nonce": "order-nonce-1",
        "authority": "admin", "command": {"cmd": "update", "args": ["all"]}});
    let mock = Mock::start(vec![
        health(),
        ("GET /v1", json!({"messages": [order], "last_seq": 1})),
        ("POST /v1", json!({"seq": 2, "body": ODD})),
    ]);
    let got = run(&home, &mock, &["update-order", "1"]);
    plain("update-order stdout", &got.stdout);
    plain("update-order stderr", &got.stderr);
    let all = format!("{}{}", got.stdout, got.stderr);
    assert!(all.contains("\\u001b[1m"), "{all}");
}
