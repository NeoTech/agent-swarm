//! Whole runs of `coor digest --help-wanted` with the vendor rule (NeoTech/agent-swarm#622) and a fake gh: the commit time of the wait is read, `--vendor` filters the list, and a PR with no `Agent:` line gets its note.

use std::sync::Mutex;

use serde_json::json;

use crate::digest::run_with;
use crate::error::CoorError;

const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
/// 2026-12-20T12:00:00Z
const NOW: i64 = 1_797_768_000;
const RULES: &str = "version = 1\nmaintainer = \"NeoTech\"\npriorities = [\"P1\", \"P3\"]\np1_reviews = 2\nreviews = 1\nother_vendor_reviews = true\nother_vendor_wait_hours = 6\n";

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|w| w.to_string()).collect()
}

fn pr(number: u64, body: &str) -> serde_json::Value {
    json!({
        "number": number, "title": format!("fix: {number}"), "author": {"login": "qsmits"},
        "isDraft": false, "headRefOid": HEAD, "headRefName": format!("issue/{number}-a"),
        "mergeable": "MERGEABLE", "labels": [{"name": "P3"}],
        "createdAt": "2026-12-19T12:00:00Z", "updatedAt": "2026-12-20T11:00:00Z",
        "body": body, "files": [], "statusCheckRollup": [], "closingIssuesReferences": []
    })
}

fn review(account: &str, agent_line: &str) -> String {
    json!({
        "a": account, "u": format!("https://x/r/{account}"), "s": "COMMENTED",
        "t": "2026-12-20T11:30:00Z",
        "b": format!("<!-- pr-reviewer: {HEAD} -->\n{agent_line}\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT")
    })
    .to_string()
}

#[test]
fn a_run_reads_the_commit_time_filters_by_vendor_and_notes_a_pr_with_no_agent_line() {
    let calls = Mutex::new(Vec::new());
    let list = json!([
        pr(41, "Agent: w41 · Claude"),
        pr(42, "Agent: w42 · Claude"),
        pr(43, "no agent line"),
    ]);
    let same = review("mkinney", "Agent: tank-claude · Claude");
    let own = review("qsmits", "Agent: q-rev · Codex");
    let gh = |args: &[String]| -> Result<String, CoorError> {
        let j = args.join(" ");
        calls.lock().expect("lock").push(j.clone());
        Ok(match j.as_str() {
            s if s.contains("digest.toml") => RULES.to_string(),
            s if s.starts_with("pr list") => list.to_string(),
            s if s.contains("/collaborators") => "mkinney\nqsmits\nNeoTech\n".into(),
            s if s.starts_with("issue list") => "[]".into(),
            s if s.contains("pulls/41/reviews") || s.contains("pulls/42/reviews") => same.clone(),
            s if s.contains("pulls/43/reviews") => own.clone(),
            // The last commit: 8 hours ago for 41 (the wait of 6 is over),
            // 2 hours ago for 42.
            s if s.contains("pulls/41/commits") && s.contains("committer") => {
                "2026-12-20T04:00:00Z\n".into()
            }
            s if s.contains("pulls/42/commits") && s.contains("committer") => {
                "2026-12-20T10:00:00Z\n".into()
            }
            _ => String::new(),
        })
    };
    let text = run_with(&s(&["--help-wanted", "--agent", "uma-agy"]), &gh, NOW).expect("text");
    assert!(text.contains("audit    #41"), "{text}");
    assert!(text.contains("review   #42"), "{text}");
    assert!(
        text.contains(
            "note: #43 has no Agent: line and a review from the account of its author (qsmits)"
        ),
        "{text}"
    );
    assert!(
        calls
            .lock()
            .expect("lock")
            .iter()
            .any(|c| c.contains("pulls/42/commits") && c.contains("committer")),
        "the commit time of a review PR is read"
    );
    // A Claude caller gets no review of the Claude PR 42 before the wait.
    let text = run_with(
        &s(&["--help-wanted", "--agent", "uma-agy", "--vendor", "claude"]),
        &gh,
        NOW,
    )
    .expect("text");
    assert!(!text.contains("#42"), "{text}");
    assert!(text.contains("audit    #41"), "{text}");
    let text = run_with(
        &s(&["--help-wanted", "--agent", "uma-agy", "--vendor", "codex"]),
        &gh,
        NOW,
    )
    .expect("text");
    assert!(text.contains("review   #42"), "{text}");
}
