//! Tests of the record step of the loop (#623): the public reason and one owed release for each thread.

use super::*;

#[test]
fn the_reason_is_a_fixed_text_with_no_path_or_pause_text() {
    let pause = "the PAUSE file: pacer: hour budget used (/home/x/agents/w1/PAUSE)";
    for (pause, when, text) in [
        (
            Some(pause),
            "at the pause",
            "the PAUSE file of the agent, for example a budget stop",
        ),
        (
            Some("the STOP file /x/STOP"),
            "at the pause",
            "the STOP file of the agent",
        ),
        (Some("HOLD from coordinator"), "after the session", "a HOLD"),
        (None, "after the session", "session ended"),
        (None, "at the end of the loop", "the loop ended"),
    ] {
        assert_eq!(reason(pause, when), text);
    }
}

fn lease(key: &str, pr: Option<u64>) -> Held {
    Held {
        key: key.into(),
        kind: String::new(),
        holder: "w1".into(),
        lease_id: String::new(),
        pr,
    }
}

#[test]
fn the_leases_owe_one_release_for_each_thread() {
    let keys = ["issue:7", "file:pr/7", "review", "file:a.md", "issue:9"];
    let leases = keys.map(|key| lease(key, None));
    assert_eq!(threads(&leases), [(7, "issue:7"), (9, "issue:9")]);
}

/// #626: the record can be on the PR of the issue. Only the link of an issue
/// lease counts, and a PR with its own lease is one thread.
#[test]
fn the_linked_pr_of_an_issue_lease_is_a_thread_too() {
    let leases = [
        lease("issue:7", Some(9)),
        lease("file:pr/9", Some(9)),
        lease("review", Some(11)),
        lease("file:a.md", Some(12)),
    ];
    assert_eq!(threads(&leases), [(7, "issue:7"), (9, "issue:7")]);
}
