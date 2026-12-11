//! Local HTTP test of `coor council` (NeoTech/agent-swarm#413): three agents run a council from seek to settle in 2 rounds through the binary and the mock broker.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::atomic::Ordering;

use common::{run, Broker};
use serde_json::{json, Value};

fn stream(agent: &str, role: &str) -> Value {
    json!({
        "agent_id": agent, "role": role, "connected_at": null, "last_seen": null,
        "streams": 1, "stale": false, "state": "live"
    })
}

fn ok(run: &run::Run) -> &str {
    assert_eq!(
        run.code,
        Some(0),
        "stdout: {}\nstderr: {}",
        run.stdout,
        run.stderr
    );
    &run.stdout
}

#[test]
fn a_council_runs_from_seek_to_settle_in_two_rounds() {
    let broker = Broker::start();
    broker.state.from_caller.store(true, Ordering::SeqCst);
    broker.state.live_ts.store(true, Ordering::SeqCst);
    *broker.state.presence.lock().unwrap() = Some(json!([
        stream("lead-1", "worker"),
        stream("w-1", "worker"),
        stream("w-2", "worker"),
        stream("viewer", "reader"),
    ]));
    let lead = broker.agent_home("lead-1");
    let w1 = broker.agent_home("w-1");
    let w2 = broker.agent_home("w-2");

    let seek = run::coor(
        &lead,
        &[
            "council",
            "seek",
            "Which lock for hot files?",
            "--options",
            "file; lease",
            "--rounds",
            "2",
        ],
    );
    assert_eq!(ok(&seek), "lead-1.1\n");

    // The seek to all wakes the monitor of a different agent.
    let woke = run::coor(&w1, &["monitor", "--once", "--from", "0"]);
    let line: Value = serde_json::from_str(ok(&woke).trim()).unwrap();
    assert_eq!(line["from"], "lead-1");
    assert_eq!(line["to"], "all");
    assert_eq!(
        line["body"],
        "COUNCIL SEEK lead-1.1: Which lock for hot files? | options: file; lease | rounds: 2"
    );

    // Round 1: an AGREE and an OBJECT; the round waits for w-2 first.
    ok(&run::coor(
        &w1,
        &["council", "reply", "lead-1.1", "agree", "lease: one lock"],
    ));
    let early = run::coor(&lead, &["council", "settle", "lead-1.1"]);
    assert_eq!(early.code, Some(5), "{}", early.stderr);
    assert!(early.stderr.contains("waits for w-2"), "{}", early.stderr);
    ok(&run::coor(
        &w2,
        &[
            "council",
            "reply",
            "lead-1.1",
            "object",
            "lease: rule 7 of #12",
        ],
    ));
    let round = run::coor(&lead, &["council", "settle", "lead-1.1"]);
    assert!(
        ok(&round).starts_with("COUNCIL lead-1.1 ROUND 2: an objection is open"),
        "{}",
        round.stdout
    );

    // Round 2: the objector withdraws and agrees; each agent agrees.
    ok(&run::coor(
        &w2,
        &["council", "reply", "lead-1.1", "withdraw", "lease"],
    ));
    ok(&run::coor(
        &w2,
        &[
            "council",
            "reply",
            "lead-1.1",
            "agree",
            "lease: fixed in #13",
        ],
    ));
    ok(&run::coor(
        &w1,
        &["council", "reply", "lead-1.1", "agree", "lease"],
    ));
    let status = run::coor(&w1, &["council", "status", "lead-1.1"]);
    assert!(ok(&status).contains("round: R2 of 2"), "{}", status.stdout);
    assert!(
        status.stdout.contains("roster: w-1 w-2"),
        "{}",
        status.stdout
    );
    assert!(
        status.stdout.contains("not replied: nobody"),
        "{}",
        status.stdout
    );
    assert!(
        status.stdout.contains("settled: ready: lease"),
        "{}",
        status.stdout
    );

    let settled = run::coor(&lead, &["council", "settle", "lead-1.1"]);
    assert!(
        ok(&settled).starts_with("COUNCIL lead-1.1 SETTLED R2: lease | "),
        "{}",
        settled.stdout
    );
    let done = run::coor(&w2, &["council", "status", "lead-1.1"]);
    assert!(ok(&done).contains("settled: yes: lease"), "{}", done.stdout);

    // The log: who sent each line to whom, each under 200 characters.
    let log = broker.state.log.lock().unwrap().clone();
    let rows: Vec<(String, String, String)> = log
        .iter()
        .map(|m| {
            (
                m["from"].as_str().unwrap().to_string(),
                m["to"].as_str().unwrap().to_string(),
                m["body"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let expect = [
        ("lead-1", "all", "COUNCIL SEEK lead-1.1:"),
        ("lead-1", "lead-1", "COUNCIL lead-1.1 WHO: w-1 w-2"),
        ("w-1", "lead-1", "COUNCIL lead-1.1 R1 AGREE lease: one lock"),
        (
            "w-2",
            "lead-1",
            "COUNCIL lead-1.1 R1 OBJECT lease: rule 7 of #12",
        ),
        ("lead-1", "all", "COUNCIL lead-1.1 ROUND 2:"),
        ("w-2", "lead-1", "COUNCIL lead-1.1 R2 WITHDRAW lease"),
        (
            "w-2",
            "lead-1",
            "COUNCIL lead-1.1 R2 AGREE lease: fixed in #13",
        ),
        ("w-1", "lead-1", "COUNCIL lead-1.1 R2 AGREE lease"),
        ("lead-1", "all", "COUNCIL lead-1.1 SETTLED R2: lease"),
    ];
    assert_eq!(rows.len(), expect.len(), "{rows:#?}");
    for ((from, to, body), (want_from, want_to, want_body)) in rows.iter().zip(expect) {
        assert_eq!((from.as_str(), to.as_str()), (want_from, want_to), "{body}");
        assert!(body.starts_with(want_body), "{body}");
        assert!(body.chars().count() < 200, "{body}");
    }

    // A settled council takes no more replies (exit 4).
    let late = run::coor(&w1, &["council", "reply", "lead-1.1", "agree", "lease"]);
    assert_eq!(late.code, Some(4), "{}", late.stderr);
    for home in [lead, w1, w2] {
        std::fs::remove_dir_all(home).unwrap();
    }
}
