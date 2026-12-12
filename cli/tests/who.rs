//! Local HTTP tests for the presence command of NeoTech/agent-swarm#63.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{run, Broker};
use serde_json::{json, Value};

#[test]
fn who_reads_channel_presence_as_a_table_or_json() {
    let broker = Broker::start();
    let home = broker.home("who");

    let table = run::coor(&home, &["who"]);
    assert_eq!(table.code, Some(0), "{}", table.stderr);
    let mut lines = table.stdout.lines();
    assert_eq!(
        lines.next().unwrap().split_whitespace().collect::<Vec<_>>(),
        [
            "AGENT",
            "ROLE",
            "CONNECTED_AT",
            "LAST_SEEN",
            "STREAMS",
            "CLIENT",
            "STATUS",
            "STATE",
            "VERSION"
        ]
    );
    assert_eq!(
        lines.next().unwrap().split_whitespace().collect::<Vec<_>>(),
        [
            "test-agent",
            "reader",
            "2026-11-30T00:00:00.000Z",
            "2026-11-30T00:05:00.000Z",
            "1",
            // Issue #463: this older broker sends no client kind.
            "unknown",
            "stale",
            "gone",
            "unknown"
        ]
    );
    assert_eq!(lines.next(), None);

    let json = run::coor(&home, &["who", "--json"]);
    assert_eq!(json.code, Some(0), "{}", json.stderr);
    assert_eq!(
        serde_json::from_str::<Value>(&json.stdout).unwrap(),
        json!({"streams": [{
            "agent_id": "test-agent",
            "role": "reader",
            "connected_at": "2026-11-30T00:00:00.000Z",
            "last_seen": "2026-11-30T00:05:00.000Z",
            "streams": 1,
            "stale": true
        }]})
    );

    // Issue #238: --live omits gone agents. This older broker sends no state, so the stale stream counts as gone.
    let live = run::coor(&home, &["who", "--live"]);
    assert_eq!(live.code, Some(0), "{}", live.stderr);
    assert_eq!(live.stdout.lines().count(), 1, "{}", live.stdout);
    let live_json = run::coor(&home, &["who", "--live", "--json"]);
    assert_eq!(live_json.stdout.trim(), r#"{"streams":[]}"#);

    let refused = run::coor(&home, &["who", "--channel", "example/other"]);
    assert_ne!(refused.code, Some(0));
    assert!(refused.stdout.is_empty());
    assert!(!refused.stderr.contains(broker.token()));
    std::fs::remove_dir_all(home).unwrap();
}
