//! Tests of the last-commit read of `coor digest --help-wanted` with a fake GitHub CLI: a failed read gives a note, and only a possible takeover gets the read (NeoTech/agent-swarm#598).

use std::sync::Mutex;

use serde_json::{json, Value};

use crate::digest::run_with;
use crate::error::CoorError;

/// 2026-12-06T12:00:00Z
const NOW: i64 = 1_796_558_400;
const NOTE: &str =
    "note: the commits of #50 could not be read; its idle time is from its last update\n";

/// A PR that got a label 10 minutes before NOW.
fn pr(mergeable: &str, labels: &[&str]) -> Value {
    json!({
        "number": 50, "title": "fix: pr 50", "author": {"login": "mkinney"},
        "isDraft": false, "headRefOid": "c0bc61782fc91c55a11a77ee46ed5677c60872e4",
        "headRefName": "issue/50-x", "mergeable": mergeable,
        "labels": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>(),
        "createdAt": "2026-12-01T00:00:00Z", "updatedAt": "2026-12-06T11:50:00Z",
        "body": "Agent: w1 · mkinney", "files": [{"path": "docs/a.md"}],
        "statusCheckRollup": [], "closingIssuesReferences": [],
    })
}

/// The output of a run for one kind, and the count of last-commit reads.
fn run(pr: Value, kind: &str, commits: Result<&str, ()>) -> (String, usize) {
    let list = Value::Array(vec![pr]).to_string();
    let reads = Mutex::new(0);
    let gh = |args: &[String]| -> Result<String, CoorError> {
        let joined = args.join(" ");
        Ok(match joined.as_str() {
            j if j.contains("digest.toml") => {
                return Err(CoorError::Transport("gh: Not Found (HTTP 404)".into()))
            }
            j if j.starts_with("pr list") => list.clone(),
            j if j.contains("/collaborators") => "mkinney\nNeoTech\nqsmits\n".into(),
            // The writer check of #590 reads the commit messages: no `Agent:` line.
            j if j.contains("pulls/50/commits") && j.contains(".commit.message") => String::new(),
            j if j.starts_with("issue list") => "[]".into(),
            j if j.contains("pulls/50/commits") => {
                *reads.lock().expect("lock") += 1;
                return commits
                    .map(str::to_string)
                    .map_err(|()| CoorError::Transport("HTTP 502".into()));
            }
            _ => String::new(),
        })
    };
    let args = ["--help-wanted", "--kind", kind, "--agent", "x1"].map(String::from);
    let text = run_with(&args, &gh, NOW).expect("run");
    let reads = *reads.lock().expect("lock");
    (text, reads)
}

/// 20 hours before NOW.
const OLD_COMMIT: &str = "2026-12-05T16:00:00Z\n";

#[test]
fn a_failed_commit_read_of_a_takeover_gives_a_note() {
    let (text, _) = run(pr("CONFLICTING", &[]), "takeover", Ok(OLD_COMMIT));
    assert!(text.contains("CONFLICTING, idle 20h"), "{text}");
    assert!(!text.contains("note:"), "{text}");

    // The fallback to the last update stays: the PR is not in the list.
    let (text, _) = run(pr("CONFLICTING", &[]), "takeover", Err(()));
    assert!(text.contains("0 takeover"), "{text}");
    assert!(text.contains(NOTE), "{text}");
}

#[test]
fn a_commit_read_without_a_date_gives_the_same_note() {
    let (text, _) = run(pr("CONFLICTING", &[]), "takeover", Ok("\n"));
    assert!(text.contains(NOTE), "{text}");
}

#[test]
fn a_pr_with_only_a_block_label_gets_the_commit_read() {
    let labels = &["needs-rework"];
    let (text, reads) = run(pr("MERGEABLE", labels), "takeover", Ok(OLD_COMMIT));
    assert!(text.contains("label needs-rework, idle 20h"), "{text}");
    assert_eq!(reads, 1);
    let (text, _) = run(pr("MERGEABLE", labels), "takeover", Err(()));
    assert!(text.contains(NOTE), "{text}");
}

#[test]
fn the_review_kind_makes_no_commit_read() {
    for (mergeable, labels) in [
        ("MERGEABLE", &[][..]),
        ("CONFLICTING", &[][..]),
        ("MERGEABLE", &["needs-rework"][..]),
    ] {
        let (text, reads) = run(pr(mergeable, labels), "review", Err(()));
        assert_eq!(reads, 0, "{mergeable} {labels:?}");
        assert!(!text.contains("note:"), "{text}");
    }
}
