//! The `--jq` flag (#393) of admin audit, churn list, metrics, model summary, queue build list and queue merge train show; the bad expression and the help of each new command. Against a loopback HTTP mock (RFC 9110).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::routes::{health, home, ok, run, Mock};
use common::run::coor;
use common::Broker;
use serde_json::json;

#[test]
fn admin_audit_jq_runs_on_each_line_and_implies_json() {
    let entries = json!({"entries": [
        {"when": "2026-12-09T01:00:00Z", "what": "token_issue", "who": "m5-admin", "target": "m5-worker-1", "why": "new"},
        {"when": "2026-12-09T02:00:00Z", "what": "command", "who": "m5-coordinator", "target": "m5-worker-1", "why": "HOLD"}
    ], "more": false});
    let mock = Mock::start(vec![health(), ("/audit", entries)]);
    let broker = Broker::start();
    let home = home(&broker);
    let run1 = run(
        &home,
        &mock,
        &[
            "admin",
            "audit",
            "--op",
            "command",
            "--jq",
            ".what + \" \" + .why",
        ],
    );
    ok(&run1, "token_issue new\ncommand HOLD\n");
    assert!(
        mock.lines()[0].contains("/audit?op=command "),
        "{:?}",
        mock.lines()
    );
    // A filter that fails on a line prints no line at all.
    let failed = run(&home, &mock, &["admin", "audit", "--jq", ".why | keys"]);
    assert_eq!(failed.code, Some(1), "{}", failed.stderr);
    assert_eq!(failed.stdout, "");
    assert!(failed.stderr.contains("--jq failed"), "{}", failed.stderr);
}

#[test]
fn churn_list_jq_filters_the_answer_and_clear_refuses_it() {
    let churn = json!({"churn": [
        {"key": "issue:7", "cycles": 4, "last_ms": 1_765_000_000_000_u64, "agents": ["m5-worker-1"]},
        {"key": "review", "cycles": 3, "last_ms": 1_765_000_000_000_u64, "agents": ["m5-worker-2"]}
    ]});
    let mock = Mock::start(vec![health(), ("/churn", churn)]);
    let broker = Broker::start();
    let home = home(&broker);
    ok(
        &run(
            &home,
            &mock,
            &[
                "churn",
                "list",
                "--jq",
                ".churn[] | select(.cycles > 3) | .key",
            ],
        ),
        "issue:7\n",
    );
    let before = mock.lines().len();
    let clear = run(&home, &mock, &["churn", "clear", "7", "--jq", "."]);
    assert_eq!(clear.code, Some(2), "{}", clear.stderr);
    assert!(clear.stderr.contains("coor churn list"), "{}", clear.stderr);
    assert_eq!(mock.lines().len(), before);
}

#[test]
fn metrics_jq_filters_the_fresh_snapshot() {
    let mock = Mock::start(vec![
        health(),
        (
            "POST /v1/channels/NeoTech/Camcraft/messages",
            json!({"seq": 41}),
        ),
        (
            "/host?agent=m5-worker-1",
            json!({"snapshot": {"reply_to": 41, "load1": 1.5, "host": "lab-7"}}),
        ),
    ]);
    let broker = Broker::start();
    let home = home(&broker);
    ok(
        &run(&home, &mock, &["metrics", "m5-worker-1", "--jq", ".load1"]),
        "1.5\n",
    );
}

#[test]
fn model_summary_jq_filters_the_answer_and_the_other_verbs_refuse_it() {
    let answer = json!({"tally": [], "agents": [{"agent_id": "m5-worker-1", "class": "local", "id": "qwen3"}]});
    let mock = Mock::start(vec![health(), ("/model", answer)]);
    let broker = Broker::start();
    let home = home(&broker);
    ok(
        &run(
            &home,
            &mock,
            &[
                "model",
                "summary",
                "--jq",
                ".agents[] | .agent_id + \" \" + .id",
            ],
        ),
        "m5-worker-1 qwen3\n",
    );
    let before = mock.lines().len();
    for verb in [vec!["check"], vec!["record", "task", "--role", "work"]] {
        let mut args = vec!["model"];
        args.extend(verb.iter());
        args.extend(["--jq", "."]);
        let refused = run(&home, &mock, &args);
        assert_eq!(refused.code, Some(2), "{args:?}: {}", refused.stderr);
        assert!(
            refused.stderr.contains("coor model summary"),
            "{}",
            refused.stderr
        );
    }
    assert_eq!(mock.lines().len(), before);
}

#[test]
fn queue_build_list_and_train_show_take_jq_and_the_changing_steps_refuse_it() {
    let build = json!({"hosts": [{"host": "lab-7", "limit": 2, "used": 1}, {"host": "lab-8", "limit": 1, "used": 0}]});
    let trains = json!({"trains": [{"id": 3, "base": "main", "state": "testing"}, {"id": 4, "base": "rel", "state": "forming"}]});
    let mock = Mock::start(vec![health(), ("/build", build), ("/queue", trains)]);
    let broker = Broker::start();
    let home = home(&broker);
    ok(
        &run(
            &home,
            &mock,
            &[
                "queue",
                "build",
                "list",
                "--jq",
                ".hosts[] | select(.used < .limit) | .host",
            ],
        ),
        "lab-7\nlab-8\n",
    );
    ok(
        &run(
            &home,
            &mock,
            &[
                "queue",
                "merge",
                "train",
                "show",
                "--base",
                "main",
                "--jq",
                ".[] | .state",
            ],
        ),
        "testing\n",
    );
    let (_, body) = mock.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(body, json!({"op": "list", "kind": "merge"}));
    let before = mock.lines().len();
    let sha = "a".repeat(40);
    for args in [
        vec!["queue", "build", "take", "--jq", "."],
        vec!["queue", "build", "release", "--jq", "."],
        vec![
            "queue", "merge", "train", "stop", "--base", "main", "--train", "3", "--reason", "x",
            "--jq", ".",
        ],
        vec![
            "queue",
            "merge",
            "train",
            "started",
            "--base",
            "main",
            "--train",
            "3",
            "--candidate",
            &sha,
            "--run",
            "9",
            "--jq",
            ".",
        ],
    ] {
        let refused = run(&home, &mock, &args);
        assert_eq!(refused.code, Some(2), "{args:?}: {}", refused.stderr);
        assert!(
            refused.stderr.contains("--jq is for"),
            "{args:?}: {}",
            refused.stderr
        );
    }
    assert_eq!(mock.lines().len(), before);
}

#[test]
fn a_bad_expression_stops_each_new_command_before_any_request() {
    let mock = Mock::start(vec![health()]);
    let broker = Broker::start();
    let home = home(&broker);
    for args in [
        vec!["admin", "audit", "--jq", ".["],
        vec!["churn", "list", "--jq", "{"],
        vec!["metrics", "m5-worker-1", "--jq", "nope("],
        vec!["model", "summary", "--jq", ".["],
        vec!["queue", "build", "list", "--jq", ".["],
        vec!["queue", "merge", "train", "show", "--jq", ".["],
        vec!["inbox", "--jq", ".["],
        vec!["token", "list", "--jq", ".["],
        vec!["admin", "profile", "list", "--jq", ".["],
        vec!["next", "--dry-run", "--issues", "-", "--jq", ".["],
    ] {
        let bad = run(&home, &mock, &args);
        assert_eq!(bad.code, Some(2), "{args:?}: {}", bad.stderr);
        assert_eq!(bad.stdout, "", "{args:?}");
        assert!(bad.stderr.contains("--jq"), "{args:?}: {}", bad.stderr);
    }
    assert!(mock.lines().is_empty(), "{:?}", mock.lines());
}

#[test]
fn the_help_of_each_new_command_names_the_flag() {
    let broker = Broker::start();
    let home = home(&broker);
    for args in [
        vec!["admin", "audit", "--help"],
        vec!["churn", "--help"],
        vec!["metrics", "--help"],
        vec!["model", "--help"],
        vec!["queue", "build", "--help"],
        vec!["queue", "merge", "train", "--help"],
        vec!["inbox", "--help"],
        vec!["token", "--help"],
        vec!["admin", "profile", "--help"],
        vec!["next", "--help"],
    ] {
        let help = coor(&home, &args);
        assert_eq!(help.code, Some(0), "{args:?}: {}", help.stderr);
        assert!(
            help.stdout.contains("--jq <expression>"),
            "{args:?}: {}",
            help.stdout
        );
    }
}
