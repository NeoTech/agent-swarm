//! Local HTTP test of a `coor council` with named voters (NeoTech/agent-swarm#666): the vote through the binary, and its status after more than 2000 later messages.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::atomic::Ordering;

use common::{run, Broker};
use serde_json::{json, Value};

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

/// Put `count` messages of other work at the end of the log.
fn fill(broker: &Broker, count: usize, ts: &Value) {
    let mut log = broker.state.log.lock().unwrap();
    for n in 0..count {
        let seq = log.len() + 1;
        log.push(json!({
            "v": 1, "seq": seq, "ts": ts, "channel": broker.state.channel,
            "from": "w-9", "to": "all", "kind": "msg", "body": format!("work {n}")
        }));
    }
}

fn replays(broker: &Broker) -> usize {
    let lines = broker.state.request_lines.lock().unwrap();
    lines
        .iter()
        .filter(|l| l.contains("messages?after="))
        .count()
}

#[test]
fn a_vote_is_found_after_a_day_of_messages() {
    let broker = Broker::start();
    broker.state.from_caller.store(true, Ordering::SeqCst);
    broker.state.live_ts.store(true, Ordering::SeqCst);
    fill(&broker, 1200, &json!("2026-11-29T10:15:02.120Z"));
    let lead = broker.agent_home("lead-1");
    let homes = ["a-1", "b-1", "c-1"].map(|agent| broker.agent_home(agent));

    let seek = [
        "council",
        "seek",
        "Merge #7?",
        "--rounds",
        "1",
        "--voters",
        "a-1 b-1 c-1",
        "--quorum",
        "majority",
        "--minutes",
        "60",
    ];
    let id = ok(&run::coor(&lead, &seek)).trim().to_string();
    // A second vote of the same seeker can be open, with its own id.
    let second = ok(&run::coor(&lead, &seek)).trim().to_string();
    assert_ne!(id, second);

    for (home, vote) in homes.iter().zip(["agree", "object", "agree"]) {
        ok(&run::coor(
            home,
            &["council", "reply", &id, vote, "yes: read the diff"],
        ));
    }
    let settled = run::coor(&lead, &["council", "settle", &id]);
    assert!(
        ok(&settled).contains(" SETTLED R1: yes | quorum majority, 2 of 3 voters"),
        "{}",
        settled.stdout
    );

    // The log grows by more than the 2000 messages that a council without
    // voters reads.
    let now = broker.state.log.lock().unwrap().last().unwrap()["ts"].clone();
    fill(&broker, 2600, &now);
    let status = run::coor(&homes[1], &["council", "status", &id]);
    let text = ok(&status);
    for part in [
        "voters: a-1 b-1 c-1 (quorum majority: 2 of 3)",
        "a-1 AGREE yes: read the diff",
        "b-1 OBJECT yes: read the diff",
        "settled: yes: yes",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    // A stop of a day-old decision reaches the same council.
    ok(&run::coor(&homes[1], &["council", "close", &id]));
    let stopped = run::coor(&lead, &["council", "status", &id]);
    assert!(
        ok(&stopped).contains("settled: no: yes was stopped"),
        "{}",
        stopped.stdout
    );

    // An id that is not in the log ends at the minute of the id. The 1200 old
    // messages are not all read: 1 request for the head and 6 pages.
    let (_, count) = id.rsplit_once('.').unwrap();
    let unknown = format!("b-1.{count}");
    let before = replays(&broker);
    let none = run::coor(&lead, &["council", "status", &unknown]);
    assert_eq!(none.code, Some(2), "{}", none.stderr);
    assert!(none.stderr.contains("14 days"), "{}", none.stderr);
    assert_eq!(replays(&broker) - before, 7);

    std::fs::remove_dir_all(lead).unwrap();
    for home in homes {
        std::fs::remove_dir_all(home).unwrap();
    }
}
