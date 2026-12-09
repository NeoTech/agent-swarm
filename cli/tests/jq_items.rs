//! The `--jq` flag (#393) of the commands that print one JSON line for each item (inbox, token list) and of `coor next --dry-run`; against a loopback HTTP mock (RFC 9110).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::routes::{health, home, ok, run, Mock};
use common::run::coor;
use common::Broker;
use serde_json::{json, Value};

fn envelope(seq: u64, body: &str) -> Value {
    json!({"v": 1, "seq": seq, "ts": "2026-12-09T00:00:00.000Z", "channel": "NeoTech/Camcraft",
        "from": "m5-coordinator", "to": "m5-scout-3", "kind": "msg", "body": body})
}

fn inbox_mock(page: Value) -> Mock {
    Mock::start(vec![
        health(),
        ("GET /v1/channels/NeoTech/Camcraft/inbox", page),
        (
            "POST /v1/channels/NeoTech/Camcraft/inbox",
            json!({"read_through": 2}),
        ),
    ])
}

#[test]
fn inbox_jq_prints_the_results_then_acknowledges_the_page() {
    let page = json!({"messages": [envelope(1, "GO"), envelope(2, "two\nlines")], "through": 2});
    let mock = inbox_mock(page);
    let broker = Broker::start();
    let home = home(&broker);
    // A string with a new line prints as one quoted line.
    ok(
        &run(&home, &mock, &["inbox", "--jq", ".body"]),
        "GO\n\"two\\nlines\"\n",
    );
    let requests = mock.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(requests[1].0.starts_with("POST "));
    assert_eq!(requests[1].1, json!({"through": 2}));
}

#[test]
fn inbox_jq_error_prints_nothing_and_leaves_the_page_unread() {
    let page = json!({"messages": [envelope(1, "GO"), envelope(2, "x")], "through": 2});
    let mock = inbox_mock(page);
    let broker = Broker::start();
    let home = home(&broker);
    let failed = run(
        &home,
        &mock,
        &[
            "inbox",
            "--jq",
            "if .seq == 2 then .body | keys else .body end",
        ],
    );
    assert_eq!(failed.code, Some(1), "{}", failed.stderr);
    assert_eq!(failed.stdout, "");
    assert!(failed.stderr.contains("seq 2"), "{}", failed.stderr);
    // Only the read: no acknowledgment.
    let lines = mock.lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("GET "));
}

#[test]
fn the_inbox_gap_line_stays_visible_with_and_without_jq() {
    let page = json!({"messages": [envelope(3, "GO")], "through": 3, "gap": {"from": 1, "to": 2}});
    let broker = Broker::start();
    let home = home(&broker);
    // Without --jq the gap line comes first on stdout, then the message line.
    let mock = inbox_mock(page.clone());
    let plain = run(&home, &mock, &["inbox"]);
    assert_eq!(plain.code, Some(0), "{}", plain.stderr);
    let lines: Vec<&str> = plain.stdout.lines().collect();
    assert_eq!(lines.len(), 2, "{}", plain.stdout);
    assert!(lines[0].contains("inbox_gap"), "{}", plain.stdout);
    assert!(lines[1].contains("\"seq\":3"), "{}", plain.stdout);
    // With --jq stdout has only results, and the gap goes to stderr.
    let mock = inbox_mock(page);
    let filtered = run(&home, &mock, &["inbox", "--jq", ".body"]);
    ok(&filtered, "GO\n");
    assert!(filtered.stderr.contains("inbox_gap"), "{}", filtered.stderr);
    assert_eq!(mock.lines().len(), 2, "{:?}", mock.lines());
}

#[test]
fn admin_profile_list_jq_filters_each_profile_and_set_refuses_it() {
    let profiles = json!({"profiles": [
        {"agent_id": "m5-worker-1", "purpose": "build"},
        {"agent_id": "m5-worker-2", "purpose": "review"}
    ]});
    let mock = Mock::start(vec![health(), ("/profiles", profiles)]);
    let broker = Broker::start();
    let home = home(&broker);
    ok(
        &run(
            &home,
            &mock,
            &["admin", "profile", "list", "--jq", ".agent_id"],
        ),
        "m5-worker-1\nm5-worker-2\n",
    );
    let before = mock.lines().len();
    let args = [
        "admin",
        "profile",
        "set",
        "m5-worker-1",
        "--purpose",
        "x",
        "--jq",
        ".",
    ];
    let refused = run(&home, &mock, &args);
    assert_eq!(refused.code, Some(2), "{}", refused.stderr);
    assert!(refused.stderr.contains("--jq is for"), "{}", refused.stderr);
    assert_eq!(mock.lines().len(), before);
}

#[test]
fn token_list_jq_filters_each_token_line_and_issue_and_revoke_refuse_it() {
    let tokens = json!({"tokens": [
        {"token_id": "0123456789abcdef", "agent": "m5-worker-1", "role": "worker", "state": "live"},
        {"token_id": "fedcba9876543210", "agent": "web-console-x", "role": "console", "state": "live"}
    ]});
    let mock = Mock::start(vec![health(), ("/tokens", tokens)]);
    let broker = Broker::start();
    let home = home(&broker);
    ok(
        &run(&home, &mock, &["token", "list", "--jq", ".agent"]),
        "m5-worker-1\nweb-console-x\n",
    );
    ok(
        &run(
            &home,
            &mock,
            &["token", "list", "--console", "--jq", ".token_id"],
        ),
        "fedcba9876543210\n",
    );
    let before = mock.lines().len();
    for args in [
        vec!["token", "issue", "m5-worker-2", "--out", "x", "--jq", "."],
        vec!["token", "revoke", "0123456789abcdef", "--jq", "."],
    ] {
        let refused = run(&home, &mock, &args);
        assert_eq!(refused.code, Some(2), "{args:?}: {}", refused.stderr);
        assert!(
            refused.stderr.contains("coor token list"),
            "{}",
            refused.stderr
        );
    }
    assert_eq!(mock.lines().len(), before);
}

#[test]
fn next_dry_run_jq_filters_the_line_and_keeps_the_exit_code() {
    let broker = Broker::start();
    let home = home(&broker);
    let issues = home.join("issues.json");
    std::fs::write(&issues, "[]").unwrap();
    let issues = issues.to_str().unwrap();
    let dry = coor(
        &home,
        &[
            "next",
            "--dry-run",
            "--issues",
            issues,
            "--jq",
            "[.dry_run, .total]",
        ],
    );
    // No free issue is exit 5, also with --jq; the filtered line still prints.
    assert_eq!(dry.code, Some(5), "{}", dry.stderr);
    assert_eq!(dry.stdout, "[true,0]\n");
    let refused = coor(&home, &["next", "--issues", issues, "--jq", "."]);
    assert_eq!(refused.code, Some(2), "{}", refused.stderr);
    assert!(
        refused.stderr.contains("coor next --dry-run"),
        "{}",
        refused.stderr
    );
}
