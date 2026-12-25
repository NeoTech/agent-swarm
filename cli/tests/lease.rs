//! `coor lease` against the local mock broker: take, renew, release, list, the exit codes and the request forms; behaviour from NeoTech/agent-swarm#7 and docs/protocol.md (sections 7, 8 and 11).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::run::{coor, coor_command, finish};
use common::Broker;
use serde_json::{json, Value};

fn line(stdout: &str) -> Value {
    assert_eq!(stdout.lines().count(), 1, "one JSON line: {stdout:?}");
    serde_json::from_str(stdout.trim()).unwrap()
}

fn calls(broker: &Broker) -> Vec<String> {
    broker.state.leases.calls.lock().unwrap().clone()
}

#[test]
fn take_prints_the_lease_and_sends_only_key_kind_and_modules() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let run = coor(
        &home,
        &["lease", "take", "1422", "--modules", "crates/post,docs/"],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stderr, "");
    let lease = line(&run.stdout);
    assert_eq!(lease["key"], "issue:1422");
    assert_eq!(lease["holder"], "m5-worker-1");
    assert_eq!(lease["kind"], "work");
    let posts = broker.state.posts.lock().unwrap().clone();
    // No time and no holder go to the broker: the broker clock and the token set them.
    assert_eq!(
        posts,
        vec![json!({"key": "issue:1422", "kind": "work", "modules": ["crates/post", "docs"]})]
    );
    let lines = broker.state.request_lines.lock().unwrap().clone();
    assert_eq!(
        lines,
        vec!["POST /v1/channels/NeoTech/Camcraft/leases HTTP/1.1"]
    );
    assert!(!run.stdout.contains(broker.token()));
}

#[test]
fn two_agents_race_for_one_lease_and_exactly_one_wins() {
    let broker = Broker::start();
    let homes = [
        broker.agent_home("m5-worker-1"),
        broker.agent_home("m5-worker-2"),
    ];
    for round in 1..=10 {
        let issue = round.to_string();
        let children: Vec<_> = homes
            .iter()
            .map(|home| {
                coor_command(home, &["lease", "take", &issue])
                    .spawn()
                    .unwrap()
            })
            .collect();
        let runs: Vec<_> = children.into_iter().map(finish).collect();
        let mut codes: Vec<_> = runs.iter().map(|run| run.code).collect();
        codes.sort();
        assert_eq!(codes, vec![Some(0), Some(4)], "round {round}");
        let won = runs.iter().find(|run| run.code == Some(0)).unwrap();
        let lost = runs.iter().find(|run| run.code == Some(4)).unwrap();
        let holder = line(&won.stdout)["holder"].as_str().unwrap().to_string();
        assert_eq!(lost.stdout, "", "the loser prints no lease");
        assert_eq!(lost.stderr.lines().count(), 1);
        assert!(
            lost.stderr
                .contains(&format!("{holder} holds issue:{round}")),
            "{}",
            lost.stderr
        );
    }
    assert_eq!(broker.state.leases.table.lock().unwrap().len(), 10);
}

#[test]
fn a_second_take_by_the_holder_renews_and_a_different_agent_gets_exit_4() {
    let broker = Broker::start();
    let holder = broker.agent_home("m5-worker-1");
    let other = broker.agent_home("m5-worker-2");
    let first = line(&coor(&holder, &["lease", "take", "7"]).stdout);
    let again = coor(&holder, &["lease", "take", "issue:7"]);
    assert_eq!(again.code, Some(0));
    assert_eq!(line(&again.stdout)["lease_id"], first["lease_id"]);
    let refused = coor(&other, &["lease", "take", "7"]);
    assert_eq!(refused.code, Some(4));
    assert_eq!(refused.stdout, "");
    assert_eq!(
        refused.stderr,
        "coor lease: you do not hold the lease: m5-worker-1 holds issue:7 until 2026-11-29T10:30:02.120Z\n"
    );
}

#[test]
fn renew_is_one_heartbeat_and_only_the_holder_keeps_the_lease() {
    let broker = Broker::start();
    let holder = broker.agent_home("m5-worker-1");
    let other = broker.agent_home("m5-worker-2");
    coor(&holder, &["lease", "take", "7"]);
    coor(&holder, &["lease", "take", "file:CHANGELOG.md"]);
    let run = coor(&holder, &["lease", "renew"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let keys: Vec<Value> = line(&run.stdout)["leases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["key"].clone())
        .collect();
    assert_eq!(keys, vec![json!("file:CHANGELOG.md"), json!("issue:7")]);
    assert_eq!(calls(&broker).last().unwrap(), "POST /heartbeat");
    assert_eq!(coor(&holder, &["lease", "renew", "7"]).code, Some(0));
    // A different agent renews nothing of the holder, and learns that it holds no lease.
    let stranger = coor(&other, &["lease", "renew", "7"]);
    assert_eq!(stranger.code, Some(4));
    assert_eq!(stranger.stdout, "");
    assert_eq!(
        stranger.stderr,
        "coor lease: you do not hold the lease issue:7: it expired, or it was released\n"
    );
    let none = coor(&other, &["lease", "renew"]);
    assert_eq!(none.code, Some(0));
    assert_eq!(line(&none.stdout)["leases"], json!([]));
    // The lease of the holder expired at the broker: the next renew says so.
    broker.state.leases.table.lock().unwrap().remove("issue:7");
    assert_eq!(coor(&holder, &["lease", "renew", "7"]).code, Some(4));
}

#[test]
fn release_by_the_holder_only_and_the_key_is_one_encoded_path_part() {
    let broker = Broker::start();
    let holder = broker.agent_home("m5-worker-1");
    let other = broker.agent_home("m5-worker-2");
    coor(&holder, &["lease", "take", "file:.claude/PROCESS_VERSION"]);
    let stranger = coor(
        &other,
        &["lease", "release", "file:.claude/PROCESS_VERSION"],
    );
    assert_eq!(stranger.code, Some(4));
    assert!(
        stranger
            .stderr
            .contains("m5-worker-1 holds file:.claude/PROCESS_VERSION"),
        "{}",
        stranger.stderr
    );
    let run = coor(
        &holder,
        &["lease", "release", "file:.claude/PROCESS_VERSION"],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(line(&run.stdout)["op"], "release");
    assert_eq!(
        calls(&broker).last().unwrap(),
        "DELETE /leases/file%3A.claude%2FPROCESS_VERSION"
    );
    let gone = coor(
        &holder,
        &["lease", "release", "file:.claude/PROCESS_VERSION"],
    );
    assert_eq!(gone.code, Some(4), "no lease to release");
    assert_eq!(gone.stderr.lines().count(), 1);
    assert!(broker.state.leases.table.lock().unwrap().is_empty());
}

#[test]
fn the_review_lock_needs_the_pull_request_and_holds_one_review() {
    let broker = Broker::start();
    let first = broker.agent_home("review-1");
    let second = broker.agent_home("review-2");
    let missing = coor(&first, &["lease", "take", "review"]);
    assert_eq!(missing.code, Some(2));
    assert!(calls(&broker).is_empty(), "refused before any network call");
    let run = coor(&first, &["lease", "take", "review", "--pr", "4410"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(line(&run.stdout)["pr"], 4410);
    assert_eq!(
        broker.state.posts.lock().unwrap()[0],
        json!({"key": "review", "kind": "review", "pr": 4410})
    );
    let busy = coor(&second, &["lease", "take", "review", "--pr", "4411"]);
    assert_eq!(busy.code, Some(4));
    assert!(busy.stderr.contains("review-1 holds review"));
    assert_eq!(coor(&first, &["lease", "release", "review"]).code, Some(0));
    assert_eq!(
        coor(&second, &["lease", "take", "review", "--pr", "4411"]).code,
        Some(0)
    );
}

#[test]
fn a_module_overlap_is_a_warning_on_stderr_and_the_take_succeeds() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-2");
    *broker.state.leases.overlap.lock().unwrap() = vec!["issue:1".into(), "issue:3".into()];
    let run = coor(&home, &["lease", "take", "2", "--modules", "crates/post"]);
    assert_eq!(run.code, Some(0));
    assert_eq!(
        run.stderr,
        "coor lease: warning: your modules overlap the lease issue:1, issue:3\n"
    );
    assert_eq!(line(&run.stdout)["overlap"], json!(["issue:1", "issue:3"]));
}

#[test]
fn list_prints_the_live_leases_as_one_line() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    coor(&home, &["lease", "take", "7"]);
    let run = coor(&broker.agent_home("m5-scout-3"), &["lease", "list"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let answer = line(&run.stdout);
    assert_eq!(answer["leases"][0]["holder"], "m5-worker-1");
    assert_eq!(calls(&broker).last().unwrap(), "GET /leases");
}

#[test]
fn a_lost_answer_is_tried_again_and_the_second_take_is_a_renew() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    broker
        .state
        .drop_posts
        .store(1, std::sync::atomic::Ordering::SeqCst);
    let run = coor(&home, &["lease", "take", "7"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(line(&run.stdout)["holder"], "m5-worker-1");
    assert_eq!(calls(&broker), vec!["POST /leases", "POST /leases"]);
    assert_eq!(
        broker.state.leases.table.lock().unwrap().len(),
        1,
        "one lease, not two"
    );
}

#[test]
fn the_reason_of_a_forced_release_is_the_one_query_value() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    coor(&home, &["lease", "take", "7"]);
    let run = coor(
        &home,
        &[
            "lease",
            "release",
            "7",
            "--reason",
            "the worker session ended & more?",
        ],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        broker.state.request_lines.lock().unwrap().last().unwrap(),
        "DELETE /v1/channels/NeoTech/Camcraft/leases/issue%3A7?reason=the%20worker%20session%20ended%20%26%20more%3F HTTP/1.1"
    );
    // A bad reason costs no request.
    let before = calls(&broker).len();
    for bad in ["", "two\nlines"] {
        assert_eq!(
            coor(&home, &["lease", "release", "7", "--reason", bad]).code,
            Some(2),
            "{bad:?}"
        );
    }
    assert_eq!(calls(&broker).len(), before);
}

#[test]
fn a_release_whose_answer_is_lost_is_done_and_is_not_exit_4() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    coor(&home, &["lease", "take", "7"]);
    // The broker releases the lease, but the first answer does not arrive.
    broker
        .state
        .leases
        .drop_answers
        .store(1, std::sync::atomic::Ordering::SeqCst);
    let run = coor(&home, &["lease", "release", "7"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        line(&run.stdout),
        json!({"op": "release", "key": "issue:7", "answer_lost": true})
    );
    assert_eq!(
        run.stderr,
        "coor lease: note: an attempt got no answer, and no live lease has the key issue:7 now: the release is done\n"
    );
    assert_eq!(
        calls(&broker)[1..],
        ["DELETE /leases/issue%3A7", "DELETE /leases/issue%3A7"]
    );
    assert!(broker.state.leases.table.lock().unwrap().is_empty());
    // With no lost answer, a release of a key that has no lease stays exit code 4.
    let gone = coor(&home, &["lease", "release", "7"]);
    assert_eq!(gone.code, Some(4));
    assert_eq!(gone.stdout, "");
    // A different agent holds the key at the second attempt: the refusal is not hidden.
    coor(&home, &["lease", "take", "8"]);
    broker
        .state
        .leases
        .drop_answers
        .store(1, std::sync::atomic::Ordering::SeqCst);
    let other = coor(
        &broker.agent_home("m5-worker-2"),
        &["lease", "release", "8"],
    );
    assert_eq!(other.code, Some(4));
    assert!(
        other.stderr.contains("m5-worker-1 holds issue:8"),
        "{}",
        other.stderr
    );
}

#[test]
fn bad_words_and_a_bad_token_fail_cleanly() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    for bad in [
        vec!["lease"],
        vec!["lease", "take"],
        vec!["lease", "take", "seven"],
        vec!["lease", "take", "7", "--kind", "file"],
        vec!["lease", "take", "7", "--modules", "../etc"],
        vec!["lease", "take", "7", "--ttl", "99999"],
        vec!["lease", "steal", "7"],
        vec!["lease", "release"],
    ] {
        let run = coor(&home, &bad);
        assert_eq!(run.code, Some(2), "{bad:?}");
        assert_eq!(run.stdout, "");
        assert_eq!(run.stderr.lines().count(), 1, "{bad:?}");
    }
    assert!(
        calls(&broker).is_empty(),
        "no request for a bad command line"
    );
    let help = coor(&home, &["lease", "--help"]);
    assert_eq!(help.code, Some(0));
    assert!(help.stdout.contains("coor lease take <key>"));
    // An unknown token: exit 1, one line, and the token is not in the output.
    common::write_credentials(&home, "token = \"not-a-known-token-123\"\n", 0o600);
    let run = coor(&home, &["lease", "take", "7"]);
    assert_eq!(run.code, Some(1));
    assert_eq!(run.stderr.lines().count(), 1);
    assert!(run.stderr.contains("HTTP 401 unauthorized"));
    assert!(!run.stderr.contains("not-a-known-token-123"));
    assert!(broker.state.leases.table.lock().unwrap().is_empty());
}

#[test]
fn broker_down_gives_exit_6_and_one_stderr_line() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let dead = format!("http://{}", common::free_addr());
    common::run::credentials_for(&home, &dead);
    let run = coor(&home, &["lease", "list", "--worker-url", &dead]);
    assert_eq!(run.code, Some(6));
    assert_eq!(run.stdout, "");
    assert_eq!(run.stderr.lines().count(), 1);
    assert!(
        run.stderr.starts_with("coor lease: connection failed"),
        "{}",
        run.stderr
    );
}
