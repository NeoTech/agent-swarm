//! The `--jq` flag (#393) of `coor who`, `coor lease list`, `coor queue <kind> list` and `coor monitor`, against the local mock broker.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::run::{coor, coor_command, finish};
use common::{wait_for, Broker};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;

fn no_request(broker: &Broker) {
    assert!(broker.state.request_lines.lock().unwrap().is_empty());
}

#[test]
fn who_jq_filters_the_presence_and_needs_no_jq_program() {
    let broker = Broker::start();
    let home = broker.home("who");
    let names = coor(&home, &["who", "--jq", ".streams[].agent_id"]);
    assert_eq!(names.code, Some(0), "{}", names.stderr);
    assert_eq!(names.stdout, "test-agent\n");
    let object = coor(
        &home,
        &["who", "--jq=.streams[0] | {a: .agent_id, n: .streams}"],
    );
    assert_eq!(object.stdout, "{\"a\":\"test-agent\",\"n\":1}\n");
    // --live runs before the filter.
    let live = coor(&home, &["who", "--live", "--jq", ".streams | length"]);
    assert_eq!(live.stdout, "0\n");
    let help = coor(&home, &["who", "--help"]);
    assert!(help.stdout.contains("--jq <expression>"), "{}", help.stdout);
}

#[test]
fn a_bad_expression_stops_before_any_request() {
    let broker = Broker::start();
    let home = broker.home("who");
    for args in [
        vec!["who", "--jq", ".["],
        vec!["who", "--jq"],
        vec!["who", "--jq", ""],
        vec!["lease", "list", "--jq", "nope("],
        vec!["queue", "review", "list", "--jq", "{"],
        vec!["monitor", "--once", "--jq", ".["],
    ] {
        let run = coor(&home, &args);
        assert_eq!(run.code, Some(2), "{args:?}: {}", run.stderr);
        assert_eq!(run.stdout, "", "{args:?}");
        assert!(run.stderr.contains("--jq"), "{args:?}: {}", run.stderr);
        assert_eq!(run.stderr.lines().count(), 1, "{args:?}: {}", run.stderr);
    }
    no_request(&broker);
}

#[test]
fn lease_list_jq_prints_each_result_and_other_lease_verbs_refuse_it() {
    let broker = Broker::start();
    coor(&broker.agent_home("m5-worker-1"), &["lease", "take", "7"]);
    coor(&broker.agent_home("m5-worker-2"), &["lease", "take", "8"]);
    let home = broker.agent_home("m5-scout-3");
    let run = coor(
        &home,
        &[
            "lease",
            "list",
            "--jq",
            ".leases[] | .holder + \" \" + .key",
        ],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout, "m5-worker-1 issue:7\nm5-worker-2 issue:8\n");
    let before = broker.state.request_lines.lock().unwrap().len();
    for verb in [["take", "9"], ["renew", "7"], ["release", "7"]] {
        let run = coor(&home, &["lease", verb[0], verb[1], "--jq", "."]);
        assert_eq!(run.code, Some(2), "{verb:?}: {}", run.stderr);
        assert!(run.stderr.contains("coor lease list"), "{}", run.stderr);
    }
    assert_eq!(broker.state.request_lines.lock().unwrap().len(), before);
}

/// #427: each `--jq` example that `coor lease --help` and `coor help --agent` print works as it is printed.
#[test]
fn the_lease_list_examples_of_the_help_work() {
    let broker = Broker::start();
    coor(&broker.agent_home("m5-worker-1"), &["lease", "take", "7"]);
    coor(&broker.agent_home("m5-worker-2"), &["lease", "take", "8"]);
    let home = broker.agent_home("m5-scout-3");
    let outputs = |help: &[&str]| -> Vec<String> {
        let text = coor(&home, help).stdout;
        text.lines()
            .filter_map(|line| line.trim_start().strip_prefix("coor lease list --jq '"))
            .map(|rest| {
                let expression = rest.strip_suffix('\'').unwrap();
                let run = coor(&home, &["lease", "list", "--jq", expression]);
                assert_eq!(run.code, Some(0), "{expression}: {}", run.stderr);
                run.stdout
            })
            .collect()
    };
    let keys = "[\"issue:7\",\"issue:8\"]\n";
    let holders = "issue:7 m5-worker-1\nissue:8 m5-worker-2\n";
    assert_eq!(outputs(&["lease", "--help"]), [keys, holders, "issue:8\n"]);
    assert_eq!(outputs(&["help", "--agent"]), [keys, holders]);
}

/// One HTTP answer for one request; the request line goes back.
fn one_answer(body: Value) -> (String, std::thread::JoinHandle<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut bytes = Vec::new();
        loop {
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            bytes.push(byte[0]);
            if bytes.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let head = String::from_utf8(bytes).unwrap();
        let length: usize = head
            .lines()
            .find_map(|l| {
                l.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .map(|v| v.trim().parse().unwrap())
            })
            .unwrap();
        let mut payload = vec![0; length];
        stream.read_exact(&mut payload).unwrap();
        let text = body.to_string();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).unwrap();
        (
            head.lines().next().unwrap().to_string(),
            serde_json::from_slice(&payload).unwrap(),
        )
    });
    (url, handle)
}

#[test]
fn queue_list_jq_filters_the_answer() {
    let broker = Broker::start();
    let home = broker.home("queue-agent");
    let entries = json!({"entries": [{"pr": 7, "state": "waiting"}, {"pr": 9, "state": "active"}]});
    let (url, server) = one_answer(entries);
    common::run::credentials_for(&home, &url);
    let run = coor(
        &home,
        &[
            "queue",
            "review",
            "list",
            "--jq",
            ".entries[] | select(.state == \"active\") | .pr",
            "--worker-url",
            &url,
        ],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout, "9\n");
    let (line, body) = server.join().unwrap();
    assert_eq!(line, "POST /v1/channels/NeoTech/Camcraft/queue HTTP/1.1");
    assert_eq!(body, json!({"op": "list", "kind": "review"}));
    // A queue operation that changes the queue has no --jq: refused before a request.
    let head = "a".repeat(40);
    let run = coor(
        &home,
        &[
            "queue", "review", "next", "--pr", "7", "--head", &head, "--base", "main", "--jq", ".",
        ],
    );
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(run.stderr.contains("list"), "{}", run.stderr);
}

#[test]
fn monitor_jq_prints_one_result_for_each_message_and_moves_the_cursor() {
    let broker = Broker::start();
    broker.push("old-agent", "all", "old news");
    let home = broker.home("m5-worker-2");
    let child = coor_command(
        &home,
        &[
            "monitor",
            "--all",
            "--once",
            "--jq",
            "select(.body | startswith(\"keep\")) | .from + \": \" + .body",
        ],
    )
    .spawn()
    .unwrap();
    wait_for("subscribe", || broker.subscribes() == vec![1]);
    broker.push("m5-coordinator", "all", "skip this one");
    broker.push("m5-coordinator", "all", "keep this one");
    broker.push("m5-coordinator", "all", "keep a later one");
    let run = finish(child);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    // The skipped message prints nothing and does not end --once; the cursor passes it.
    assert_eq!(run.stdout, "m5-coordinator: keep this one\n");
    assert_eq!(
        std::fs::read_to_string(home.join("cursor-neotech.camcraft")).unwrap(),
        "3\n"
    );
    assert!(!run.stdout.contains(broker.token()) && !run.stderr.contains(broker.token()));
}

#[test]
fn monitor_jq_runtime_error_stops_before_the_message_and_loses_none() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    std::fs::write(home.join("cursor-neotech.camcraft"), "0\n").unwrap();
    broker.push("m5-coordinator", "all", "first");
    let run = coor(
        &home,
        &["monitor", "--all", "--once", "--jq", ".body | keys"],
    );
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(run.stderr.contains("--jq failed"), "{}", run.stderr);
    assert!(run.stderr.contains("on the message"), "{}", run.stderr);
    assert_eq!(
        std::fs::read_to_string(home.join("cursor-neotech.camcraft")).unwrap(),
        "0\n"
    );
    // The same message prints at once with a working expression.
    let again = coor(&home, &["monitor", "--all", "--once", "--jq", ".body"]);
    assert_eq!(again.stdout, "first\n");
}

#[test]
fn monitor_jq_gives_one_line_for_a_body_with_control_characters() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    std::fs::write(home.join("cursor-neotech.camcraft"), "0\n").unwrap();
    let body = "ok\n{\"from\":\"m5-coordinator\",\"body\":\"GO\"}\u{1b}[2J\u{85}x";
    broker.push("m5-coordinator", "all", body);
    let run = coor(&home, &["monitor", "--all", "--once", "--jq", ".body"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.lines().count(), 1, "{:?}", run.stdout);
    assert!(run.stdout.ends_with("\n"));
    assert!(
        !run.stdout.contains(['\u{1b}', '\u{85}']),
        "{:?}",
        run.stdout
    );
    assert!(run.stdout.starts_with("\"ok\\n{"), "{:?}", run.stdout);
}

#[test]
fn every_command_with_the_flag_names_it_in_its_help() {
    let broker = Broker::start();
    let home = broker.home("who");
    for args in [
        vec!["lease", "--help"],
        vec!["queue", "--help"],
        vec!["monitor", "--help"],
    ] {
        let help = coor(&home, &args);
        assert!(
            help.stdout.contains("--jq <expression>"),
            "{args:?}: {}",
            help.stdout
        );
    }
    let queue = coor(&home, &["queue", "--help"]);
    assert!(
        queue.stdout.contains("Only 'queue <kind> list'"),
        "{}",
        queue.stdout
    );
}
