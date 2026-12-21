//! Local HTTP tests of the client kind of NeoTech/agent-swarm#463: the header of the stream request and the note of `coor send --direct`; header form from docs/protocol.md (section 16).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{run, wait_for, Broker};
use coor::client_kind::ClientKind;
use coor::monitor::{self, MonitorOptions};
use coor::settings::{self, Overrides};
use serde_json::json;

#[test]
fn coor_monitor_names_its_kind_in_the_stream_request() {
    let broker = Broker::start();
    let home = broker.home("kind-monitor");
    broker.push("a1", "all", "one");
    let once = run::coor(&home, &["monitor", "--once", "--from", "0"]);
    assert_eq!(once.code, Some(0), "{}", once.stderr);
    assert_eq!(*broker.state.client_kinds.lock().unwrap(), ["monitor"]);
    assert!(broker.state.pins.lock().unwrap().is_empty());
}

/// NeoTech/agent-swarm#532: the stream names the pin of the settings folder.
#[test]
fn the_stream_request_names_the_version_pin() {
    let broker = Broker::start();
    let home = broker.home("kind-pinned");
    let config = home.join("config.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, format!("{text}pinned_version = \"v0.1.18\"\n")).unwrap();
    broker.push("a1", "all", "one");
    let once = run::coor(&home, &["monitor", "--once", "--from", "0"]);
    assert_eq!(once.code, Some(0), "{}", once.stderr);
    assert_eq!(*broker.state.pins.lock().unwrap(), ["0.1.18"]);
}

#[test]
fn the_loop_and_the_wrap_name_their_kinds() {
    let broker = Broker::start();
    let home = broker.home("kind-loop");
    broker.push("a1", "all", "one");
    let flags = Overrides {
        home: Some(home.to_string_lossy().into_owned()),
        ..Overrides::default()
    };
    let settings = settings::load(&flags, &|_| None).unwrap();
    let token = coor::credentials::load(&settings.home).unwrap();
    let wrap = ClientKind::wrap(Some("claude"), true);
    for kind in [
        ClientKind::AgentRun,
        wrap.clone(),
        wrap.with_deny(Some("0123abcd".into())),
    ] {
        let options = MonitorOptions {
            limit: Some(1),
            from: Some(0),
            client_kind: kind,
            ..MonitorOptions::default()
        };
        let (mut out, mut diag) = (Vec::new(), Vec::new());
        monitor::run(&settings, &token, &options, &mut out, &mut diag).unwrap();
    }
    wait_for("three stream requests", || {
        broker.state.client_kinds.lock().unwrap().len() == 3
    });
    let wrap = "wrap; tool=claude; nudges=on";
    assert_eq!(
        *broker.state.client_kinds.lock().unwrap(),
        ["agent-run", wrap, wrap]
    );
    // Issue #522: only a wrap names its deny policy, in a header of its own.
    assert_eq!(
        *broker.state.deny_policies.lock().unwrap(),
        ["", "none", "0123abcd"]
    );
}

#[test]
fn send_direct_notes_a_receiver_without_a_wrap_stream_and_still_sends() {
    let broker = Broker::start();
    let home = broker.home("kind-sender");
    *broker.state.presence.lock().unwrap() = Some(json!([
        {"agent_id": "wrapped", "role": "worker", "connected_at": null, "last_seen": null,
         "streams": 1, "stale": false, "client_kind": "wrap", "wrap": {"tool": "claude", "nudges": true}},
        {"agent_id": "plain", "role": "worker", "connected_at": null, "last_seen": null,
         "streams": 1, "stale": false, "client_kind": "monitor", "wrap": null}
    ]));
    let wrapped = run::coor(&home, &["send", "--direct", "--to", "wrapped", "hello"]);
    assert_eq!(wrapped.code, Some(0), "{}", wrapped.stderr);
    assert!(!wrapped.stderr.contains("note"), "{}", wrapped.stderr);

    let plain = run::coor(&home, &["send", "--direct", "--to", "plain", "hello"]);
    assert_eq!(plain.code, Some(0), "{}", plain.stderr);
    assert!(
        plain
            .stderr
            .contains("coor send: note: plain has no coor wrap stream"),
        "{}",
        plain.stderr
    );
    assert!(!plain.stderr.contains(broker.token()));
    // The send continued: both messages are in the log.
    let bodies: Vec<String> = broker
        .state
        .log
        .lock()
        .unwrap()
        .iter()
        .map(|m| m["body"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(bodies, ["DIRECT hello", "DIRECT hello"]);

    // A plain send reads no presence and prints no note.
    let lines = broker.state.request_lines.lock().unwrap().len();
    let normal = run::coor(&home, &["send", "--to", "plain", "hello"]);
    assert_eq!(normal.code, Some(0), "{}", normal.stderr);
    assert!(normal.stderr.is_empty(), "{}", normal.stderr);
    let after = broker.state.request_lines.lock().unwrap();
    assert!(
        !after[lines..].iter().any(|line| line.contains("/presence")),
        "{after:?}"
    );
}
