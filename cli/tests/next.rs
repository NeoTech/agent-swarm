//! `coor next` against the local mock broker and a fake GitHub issue list: the Pick order, skip of leased and claimed issues, lane limits, the race of agents, the retry key and the failure paths; behaviour from NeoTech/agent-swarm#9 and docs/protocol.md (section 14).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::PathBuf;

use common::next_fixtures::{
    fixed_set, issue_of, issues_file, line, rules_without_limits, HAND_PICK,
};
use common::run::{coor, coor_command, finish, Run};
use common::Broker;
use serde_json::json;

#[test]
fn next_gives_the_issue_of_the_hand_pick_and_takes_its_lease() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let file = issues_file(&home, &fixed_set());
    let run = coor(&home, &["next", "--issues", &file]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stderr, "");
    let lease = line(&run.stdout);
    assert_eq!(
        (
            lease["key"].as_str(),
            lease["holder"].as_str(),
            lease["kind"].as_str(),
            lease["lane"].as_str()
        ),
        (
            Some("issue:104"),
            Some("m5-worker-1"),
            Some("work"),
            Some("bug")
        )
    );
    assert_eq!(broker.state.leases.table.lock().unwrap().len(), 1);
    let lines = broker.state.request_lines.lock().unwrap().clone();
    assert_eq!(
        lines,
        vec![
            "GET /v1/channels/NeoTech/Camcraft/leases HTTP/1.1",
            "POST /v1/channels/NeoTech/Camcraft/next HTTP/1.1"
        ]
    );
    // The broker gets issue numbers, lane names, limits and the retry key. It gets no issue text, time or holder.
    let posts = broker.state.posts.lock().unwrap().clone();
    assert_eq!(posts.len(), 1);
    let mut fields: Vec<&String> = posts[0].as_object().unwrap().keys().collect();
    fields.sort();
    assert_eq!(fields, ["candidates", "limits", "nonce", "used"]);
    let sent: Vec<u64> = posts[0]["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["issue"].as_u64().unwrap())
        .collect();
    assert_eq!(sent, HAND_PICK);
    assert_eq!(
        posts[0]["candidates"][0],
        json!({"issue": 104, "lane": "bug"})
    );
    assert_eq!(posts[0]["limits"], json!({"bug": 2, "enhancement": 2}));
    assert_eq!(
        posts[0]["used"],
        json!({"bug": 1, "enhancement": 1}),
        "the claimed issues 106 and 204 hold one slot each"
    );
    assert!(!posts[0].to_string().contains("ISSUE-TITLE-TEXT"));
    assert!(!run.stdout.contains(broker.token()) && !run.stdout.contains("ISSUE-TITLE-TEXT"));
}

#[test]
fn each_call_gives_the_next_issue_of_the_pick_order_and_then_exit_5() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let file = issues_file(&home, &fixed_set());
    let rules = rules_without_limits(&home);
    let mut given = Vec::new();
    for _ in 0..HAND_PICK.len() {
        given.push(issue_of(&coor(
            &home,
            &["next", "--issues", &file, "--rules", &rules],
        )));
    }
    assert_eq!(
        given, HAND_PICK,
        "the same issues as the hand Pick, in the same order"
    );
    let empty = coor(&home, &["next", "--issues", &file, "--rules", &rules]);
    assert_eq!((empty.code, empty.stdout.as_str()), (Some(5), ""));
    assert_eq!(empty.stderr.lines().count(), 1);
    assert!(
        empty.stderr.contains("no issue is free"),
        "{}",
        empty.stderr
    );
    // The skipped issues never got a lease.
    let table = broker.state.leases.table.lock().unwrap();
    for skipped in [106, 107, 108, 109, 111, 204] {
        assert!(
            !table.contains_key(&format!("issue:{skipped}")),
            "{skipped}"
        );
    }
}

#[test]
fn the_lane_limit_of_two_holds_with_the_claims_of_github() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let file = issues_file(&home, &fixed_set());
    // Bug lane: 106 is `claimed` on GitHub, so one slot is free. The same for the enhancement lane (204).
    assert_eq!(issue_of(&coor(&home, &["next", "--issues", &file])), 104);
    assert_eq!(
        issue_of(&coor(&home, &["next", "--issues", &file])),
        203,
        "the bug lane is full: the first enhancement"
    );
    let full = coor(&home, &["next", "--issues", &file]);
    assert_eq!((full.code, full.stdout.as_str()), (Some(5), ""));
    assert!(
        full.stderr.contains("in a lane that is full"),
        "{}",
        full.stderr
    );
    // A release frees the slot.
    assert_eq!(coor(&home, &["lease", "release", "104"]).code, Some(0));
    assert_eq!(
        issue_of(&coor(&home, &["next", "--issues", &file, "--lane", "bug"])),
        104
    );
    let lane = coor(&home, &["next", "--issues", &file, "--lane", "enhancement"]);
    assert_eq!(lane.code, Some(5));
}

#[test]
fn a_leased_issue_is_skipped_and_the_options_select() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let other = broker.agent_home("m5-worker-2");
    let file = issues_file(&home, &fixed_set());
    let rules = rules_without_limits(&home);
    assert_eq!(coor(&other, &["lease", "take", "104"]).code, Some(0));
    assert_eq!(
        coor(&home, &["lease", "take", "103", "--kind", "research"]).code,
        Some(0)
    );
    assert_eq!(
        issue_of(&coor(
            &home,
            &["next", "--issues", &file, "--rules", &rules]
        )),
        101
    );
    assert_eq!(
        issue_of(&coor(
            &home,
            &[
                "next",
                "--issues",
                &file,
                "--rules",
                &rules,
                "--lane",
                "enhancement"
            ]
        )),
        203
    );
    assert_eq!(
        issue_of(&coor(
            &home,
            &["next", "--issues", &file, "--rules", &rules, "--effort", "max"]
        )),
        202
    );
    assert_eq!(
        issue_of(&coor(
            &home,
            &[
                "next",
                "--issues",
                &file,
                "--rules",
                &rules,
                "--effort=low",
                "--lane=bug"
            ]
        )),
        105
    );
    // With the limits: the plain work lease of 104 holds a bug slot, with the claim of 106.
    let limited = coor(&other, &["next", "--issues", &file, "--lane", "bug"]);
    assert_eq!(limited.code, Some(5), "{}", limited.stdout);
}

#[test]
fn eight_agents_ask_at_the_same_time_and_no_two_get_the_same_issue() {
    let broker = Broker::start();
    let homes: Vec<PathBuf> = (1..=8)
        .map(|n| broker.agent_home(&format!("m5-worker-{n}")))
        .collect();
    let file = issues_file(&homes[0], &fixed_set());
    let rules = rules_without_limits(&homes[0]);
    let children: Vec<_> = homes
        .iter()
        .map(|home| {
            coor_command(home, &["next", "--issues", &file, "--rules", &rules])
                .spawn()
                .unwrap()
        })
        .collect();
    let runs: Vec<Run> = children.into_iter().map(finish).collect();
    let mut given: Vec<u64> = runs.iter().map(issue_of).collect();
    given.sort();
    let mut first_eight = HAND_PICK[..8].to_vec();
    first_eight.sort();
    assert_eq!(
        given, first_eight,
        "eight different issues: the first eight of the Pick order"
    );
    for run in &runs {
        let lease = line(&run.stdout);
        let table = broker.state.leases.table.lock().unwrap();
        assert_eq!(
            table[lease["key"].as_str().unwrap()]["holder"],
            lease["holder"],
            "the printed lease is the lease of the broker"
        );
    }
    // With the lane limits, the same race gives one bug and one enhancement.
    let second = Broker::start();
    let homes: Vec<PathBuf> = (1..=6)
        .map(|n| second.agent_home(&format!("m5-worker-{n}")))
        .collect();
    let file = issues_file(&homes[0], &fixed_set());
    let children: Vec<_> = homes
        .iter()
        .map(|home| {
            coor_command(home, &["next", "--issues", &file])
                .spawn()
                .unwrap()
        })
        .collect();
    let runs: Vec<Run> = children.into_iter().map(finish).collect();
    let mut codes: Vec<_> = runs.iter().map(|run| run.code).collect();
    codes.sort();
    assert_eq!(
        codes,
        vec![Some(0), Some(0), Some(5), Some(5), Some(5), Some(5)]
    );
    let mut won: Vec<u64> = runs
        .iter()
        .filter(|run| run.code == Some(0))
        .map(issue_of)
        .collect();
    won.sort();
    assert_eq!(won, vec![104, 203]);
    assert!(runs
        .iter()
        .filter(|run| run.code == Some(5))
        .all(|run| run.stdout.is_empty()));
}

#[test]
fn a_claim_comment_of_a_contributor_holds_the_issue() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let mut set = fixed_set();
    // A claim comment far in the future is always newer than 48 hours.
    set[3]["comments"] = json!([{"author": {"login": "sam"}, "authorAssociation": "NONE", "body": "/claim", "createdAt": "2999-01-01T00:00:00Z"}]);
    // The claim comment of a collaborator is not the record: the label is.
    set[0]["comments"] = json!([{"author": {"login": "kim"}, "authorAssociation": "COLLABORATOR", "body": "claimed: old text", "createdAt": "2999-01-01T00:00:00Z"}]);
    let file = issues_file(&home, &set);
    let rules = rules_without_limits(&home);
    assert_eq!(
        issue_of(&coor(
            &home,
            &["next", "--issues", &file, "--rules", &rules]
        )),
        101
    );
    assert_eq!(
        issue_of(&coor(
            &home,
            &["next", "--issues", &file, "--rules", &rules]
        )),
        103
    );
    assert!(!broker
        .state
        .leases
        .table
        .lock()
        .unwrap()
        .contains_key("issue:104"));
}

#[test]
fn a_lost_answer_is_tried_again_with_the_same_key_and_gives_one_lease() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let file = issues_file(&home, &fixed_set());
    let rules = rules_without_limits(&home);
    // One lost answer: coor sends the request again with the same retry key.
    broker
        .state
        .drop_posts
        .store(1, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        issue_of(&coor(
            &home,
            &["next", "--issues", &file, "--rules", &rules]
        )),
        104
    );
    assert_eq!(
        broker.state.leases.table.lock().unwrap().len(),
        1,
        "the retry made no second lease"
    );
    let posts = broker.state.posts.lock().unwrap().clone();
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[0]["nonce"], posts[1]["nonce"]);
    // Each attempt lost: exit code 1, no lease on stdout, and the retry key on stderr.
    broker
        .state
        .drop_posts
        .store(3, std::sync::atomic::Ordering::SeqCst);
    let lost = coor(&home, &["next", "--issues", &file, "--rules", &rules]);
    assert_eq!((lost.code, lost.stdout.as_str()), (Some(1), ""));
    assert_eq!(lost.stderr.lines().count(), 1);
    let key = lost
        .stderr
        .split("--nonce ")
        .nth(1)
        .and_then(|rest| rest.split(',').next())
        .unwrap()
        .to_string();
    assert_eq!(
        broker.state.leases.table.lock().unwrap().len(),
        2,
        "the broker gave a lease that the caller did not see"
    );
    // The same command with the key finds that lease. It does not take a third issue.
    let found = coor(
        &home,
        &[
            "next", "--issues", &file, "--rules", &rules, "--nonce", &key,
        ],
    );
    assert_eq!(issue_of(&found), 101);
    assert_eq!(broker.state.leases.table.lock().unwrap().len(), 2);
    assert!(!lost.stderr.contains(broker.token()));
}
