//! Tests of the GitHub reader thread (issue #388): the pause, closed PRs and the state interval, against a local server.
use super::super::pr_state::tests::{serve, HEAD};
use super::super::Update;
use super::{reader_at, Fetch};
use serde_json::json;
use std::sync::mpsc::channel;

fn issue(state: &str) -> String {
    json!({"title": "t", "labels": [], "state": state, "pull_request": {}}).to_string()
}
fn pull() -> String {
    json!({"draft": false, "mergeable": true, "head": {"sha": HEAD}}).to_string()
}

/// Run the reader on `batches` against a server that answers `calls` requests; return the updates.
fn run(
    routes: Vec<(&'static str, u16, String)>,
    calls: usize,
    batches: Vec<Vec<u64>>,
) -> Vec<Update> {
    let (base, server) = serve(routes, calls);
    let (ask, requests) = channel();
    let (updates, got) = channel();
    for batch in batches {
        ask.send(batch).unwrap();
    }
    drop(ask);
    reader_at(&base, "example/repo", requests, &updates);
    drop(updates);
    server.join().unwrap();
    got.iter().collect()
}

/// A short text of the updates, for a failure message (`Update` has no `Debug`).
fn describe(updates: &[Update]) -> String {
    updates
        .iter()
        .map(|update| match update {
            Update::Github(n, Fetch::Data(d)) => format!("github {n} data {}", d.is_some()),
            Update::Github(n, Fetch::Paused(_)) => format!("github {n} paused"),
            Update::PrState(n, Fetch::Data(d)) => format!("state {n} data {}", d.is_some()),
            Update::PrState(n, Fetch::Paused(_)) => format!("state {n} paused"),
            _ => "other".to_owned(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[test]
fn a_pause_on_the_pr_calls_drops_the_issue_answer_and_stops_the_batch() {
    // Two calls only: the issue and `pulls/5`. A third call would be refused and show as a
    // failed answer for number 6.
    let got = run(
        vec![
            ("/issues/5", 200, issue("open")),
            ("/pulls/5", 403, "{}".to_owned()),
        ],
        2,
        vec![vec![5, 6]],
    );
    assert_eq!(got.len(), 2, "no state update: {}", describe(&got));
    assert!(
        matches!(&got[0], Update::Github(5, Fetch::Paused(_))),
        "{}",
        describe(&got)
    );
    assert!(
        matches!(&got[1], Update::Github(6, Fetch::Paused(_))),
        "{}",
        describe(&got)
    );
}

#[test]
fn a_closed_pr_gets_no_state_call() {
    let got = run(vec![("/issues/5", 200, issue("closed"))], 1, vec![vec![5]]);
    assert_eq!(got.len(), 1, "{}", describe(&got));
    assert!(matches!(&got[0], Update::Github(5, Fetch::Data(Some(i))) if i.closed));
}

#[test]
fn an_open_pr_state_is_read_once_in_the_state_interval() {
    // First batch: the issue, the pull, the runs, the reviews (4 calls). Second batch: the
    // issue only (1 call), because the state is fresh.
    let routes = vec![
        ("/issues/5", 200, issue("open")),
        ("/check-runs", 200, json!({"check_runs": []}).to_string()),
        ("/reviews", 200, "[]".to_owned()),
        ("/pulls/5", 200, pull()),
    ];
    let got = run(routes, 5, vec![vec![5], vec![5]]);
    let states = got
        .iter()
        .filter(|u| matches!(u, Update::PrState(5, Fetch::Data(Some(_)))))
        .count();
    let issues = got
        .iter()
        .filter(|u| matches!(u, Update::Github(5, Fetch::Data(Some(_)))))
        .count();
    assert_eq!((issues, states), (2, 1), "{}", describe(&got));
}
