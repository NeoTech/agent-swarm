//! Queue CLI HTTP boundary tests for issue #82, using local sockets and temporary credentials only.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{run, Broker};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

struct Captured {
    line: String,
    body: Value,
    authorized: bool,
    protocol: bool,
}

fn server(status: u16, body: Value, token: &str) -> (String, Receiver<Captured>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let token = token.to_string();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut bytes = Vec::new();
        let end = loop {
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            bytes.push(byte[0]);
            if bytes.ends_with(b"\r\n\r\n") {
                break bytes.len();
            }
            assert!(bytes.len() < 16384);
        };
        let head = String::from_utf8(bytes[..end].to_vec()).unwrap();
        let headers: Vec<_> = head.lines().collect();
        let length = headers
            .iter()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .map(str::trim)
                    .map(str::to_string)
            })
            .unwrap()
            .parse::<usize>()
            .unwrap();
        let mut payload = vec![0; length];
        stream.read_exact(&mut payload).unwrap();
        let captured = Captured {
            line: headers[0].to_string(),
            body: serde_json::from_slice(&payload).unwrap(),
            authorized: headers
                .iter()
                .any(|line| line.eq_ignore_ascii_case(&format!("authorization: Bearer {token}"))),
            protocol: headers
                .iter()
                .any(|line| line.eq_ignore_ascii_case("coor-protocol: 1")),
        };
        tx.send(captured).unwrap();
        let body = body.to_string();
        write!(stream, "HTTP/1.1 {status} Result\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    });
    (url, rx)
}

fn active_entry() -> Value {
    json!({
        "kind": "review", "pr": 82, "head": "a".repeat(40), "base": "main",
        "agent": "queue-agent", "state": "active", "lease_id": "abcdefghijklmnop",
        "taken_at": 1_000, "expires_at": 901_000, "hard_limit": 5_401_000
    })
}

#[test]
fn queue_sends_exact_pr_identity_and_generation_to_the_channel() {
    let broker = Broker::start();
    let home = broker.home("queue-agent");
    let head = "a".repeat(40);
    let lease = "abcdefghijklmnop";
    for op in ["enqueue", "next", "check", "release"] {
        let (url, request) = server(200, active_entry(), broker.token());
        let mut args = vec![
            "queue",
            "review",
            op,
            "--pr",
            "82",
            "--head",
            &head,
            "--base",
            "main",
            "--worker-url",
            &url,
        ];
        if op == "enqueue" {
            args.extend(["--host", "build-host"]);
        }
        if op == "check" || op == "release" {
            args.extend(["--lease-id", lease]);
        }
        run::credentials_for(&home, &url);
        let output = run::coor(&home, &args);
        assert_eq!(output.code, Some(0), "{}", output.stderr);
        assert_eq!(
            serde_json::from_str::<Value>(&output.stdout).unwrap()["pr"],
            82
        );
        assert!(!output.stdout.contains(broker.token()));
        assert!(!output.stderr.contains(broker.token()));
        let request = request.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            request.line,
            "POST /v1/channels/NeoTech/Camcraft/queue HTTP/1.1"
        );
        assert!(request.authorized && request.protocol);
        assert_eq!(request.body["op"], op);
        assert_eq!(request.body["kind"], "review");
        assert_eq!(request.body["pr"], 82);
        assert_eq!(request.body["head"], head);
        assert_eq!(request.body["base"], "main");
        assert!(request.body.get("worker_url").is_none());
        if op == "check" || op == "release" {
            assert_eq!(request.body["lease_id"], lease);
        }
    }
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn queue_refusals_have_the_documented_exit_codes_and_no_secret() {
    let broker = Broker::start();
    let home = broker.home("queue-agent");
    let head = "a".repeat(40);
    for (code, exit) in [
        ("not_holder", 4),
        ("stale_head", 4),
        ("lease_held", 4),
        ("queue_wait", 5),
        ("github_unavailable", 1),
    ] {
        let (url, request) = server(
            409,
            json!({"error": {"code": code, "message": format!("refused {}", broker.token())}}),
            broker.token(),
        );
        run::credentials_for(&home, &url);
        let output = run::coor(
            &home,
            &[
                "queue",
                "review",
                "check",
                "--pr",
                "82",
                "--head",
                &head,
                "--base",
                "main",
                "--lease-id",
                "abcdefghijklmnop",
                "--worker-url",
                &url,
            ],
        );
        assert_eq!(output.code, Some(exit));
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.contains(broker.token()));
        request.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn admin_queue_alias_uses_the_same_authenticated_channel_route() {
    let broker = Broker::start();
    let home = broker.home("queue-admin");
    let (url, request) = server(
        200,
        json!({"hold": true, "reason": "release freeze"}),
        broker.token(),
    );
    run::credentials_for(&home, &url);
    let output = run::coor(
        &home,
        &[
            "admin",
            "queue",
            "merge",
            "hold",
            "--hold",
            "true",
            "--reason",
            "release freeze",
            "--worker-url",
            &url,
        ],
    );
    assert_eq!(output.code, Some(0), "{}", output.stderr);
    let request = request.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(request.authorized);
    assert_eq!(
        request.body,
        json!({"op": "hold", "kind": "merge", "hold": true, "reason": "release freeze"})
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn next_and_check_accept_the_token_agent_when_config_agent_id_differs() {
    // Issue #147: the broker names the lease holder by the token (gh-<id>).
    // The agent_id text in config.toml is free text and can differ.
    let broker = Broker::start();
    let home = broker.home("sarges_merger-1");
    let head = "a".repeat(40);
    for op in ["next", "check"] {
        let mut entry = active_entry();
        entry["kind"] = json!("merge");
        entry["agent"] = json!("gh-168627");
        let (url, request) = server(200, entry, broker.token());
        let mut args = vec![
            "queue",
            "merge",
            op,
            "--pr",
            "82",
            "--head",
            &head,
            "--base",
            "main",
            "--worker-url",
            &url,
        ];
        if op == "check" {
            args.extend(["--lease-id", "abcdefghijklmnop"]);
        }
        run::credentials_for(&home, &url);
        let output = run::coor(&home, &args);
        request.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(output.code, Some(0), "{op}: {}", output.stderr);
        let lease: Value = serde_json::from_str(&output.stdout).unwrap();
        assert_eq!(lease["agent"], "gh-168627");
    }
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn queue_refuses_malformed_success_responses_and_wrong_lease_identity() {
    let broker = Broker::start();
    let home = broker.home("queue-agent");
    let head = "a".repeat(40);
    let mut bad = vec![json!({}), json!([]), json!({"pr": 82})];
    for (field, value) in [
        ("pr", json!(83)),
        ("head", json!("b".repeat(40))),
        ("base", json!("other")),
        ("kind", json!("merge")),
        ("agent", json!("bad agent")),
        ("state", json!("reserved")),
        ("lease_id", json!("ponmlkjihgfedcba")),
        ("expires_at", json!(0)),
        ("hard_limit", json!(2_000)),
        ("taken_at", json!("1_000")),
    ] {
        let mut entry = active_entry();
        entry[field] = value;
        bad.push(entry);
    }
    for (case, body) in bad.into_iter().enumerate() {
        let (url, request) = server(200, body, broker.token());
        run::credentials_for(&home, &url);
        let output = run::coor(
            &home,
            &[
                "queue",
                "review",
                "check",
                "--pr",
                "82",
                "--head",
                &head,
                "--base",
                "main",
                "--lease-id",
                "abcdefghijklmnop",
                "--worker-url",
                &url,
            ],
        );
        assert_eq!(output.code, Some(1), "case {case}: {}", output.stderr);
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.contains(broker.token()));
        request.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    std::fs::remove_dir_all(home).unwrap();
}
