//! Tests of the fail-closed GitHub reads of `coor digest` with a fake GitHub CLI: an unread diff, a stopped read thread, the list limit, his word for the head and the CI state (NeoTech/agent-swarm#351, independent review of PR #354).

use serde_json::{json, Value};

use crate::digest::run_with;
use crate::error::CoorError;

const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
/// 2026-12-06T12:00:00Z
const NOW: i64 = 1_796_558_400;

fn pr_json(number: u64, files: &[&str]) -> Value {
    json!({
        "number": number, "title": format!("fix: pr {number}"), "author": {"login": "mkinney"},
        "isDraft": false, "headRefOid": HEAD, "mergeable": "MERGEABLE",
        "labels": [], "createdAt": "2026-12-01T00:00:00Z", "body": "Agent: w1 · mkinney",
        "files": files.iter().map(|f| json!({"path": f})).collect::<Vec<_>>(),
        "statusCheckRollup": [], "closingIssuesReferences": [],
    })
}

/// A fake GitHub with this PR list; `special` answers first, then the
/// plain answers.
fn digest_of(
    list: Value,
    special: impl Fn(&str) -> Option<Result<String, CoorError>> + Sync,
) -> Result<String, CoorError> {
    let list = list.to_string();
    let gh = move |args: &[String]| -> Result<String, CoorError> {
        let joined = args.join(" ");
        if let Some(answer) = special(&joined) {
            return answer;
        }
        Ok(match joined.as_str() {
            j if j.contains("digest.toml") => {
                return Err(CoorError::Transport("gh: Not Found (HTTP 404)".into()))
            }
            j if j.starts_with("pr list") => list.clone(),
            j if j.contains("/collaborators") => "mkinney\nNeoTech\nqsmits\n".into(),
            j if j.starts_with("issue list") => "[]".into(),
            j if j.starts_with("pr diff") => "+ok\n".into(),
            _ => String::new(),
        })
    };
    run_with(&[], &gh, NOW)
}

#[test]
fn a_failed_diff_read_is_a_safety_pr() {
    let text = digest_of(Value::Array(vec![pr_json(20, &["docs/a.md"])]), |j| {
        j.starts_with("pr diff 20")
            .then(|| Err(CoorError::Transport("HTTP 502".into())))
    })
    .expect("digest");
    assert!(
        text.contains("#20 P- mkinney · fix: pr 20 · waits: safety (diff not read)\n"),
        "{text}"
    );
}

#[test]
fn a_stopped_diff_thread_is_a_safety_pr() {
    let text = digest_of(Value::Array(vec![pr_json(21, &["docs/a.md"])]), |j| {
        if j.starts_with("pr diff 21") {
            panic!("the read thread stops");
        }
        None
    })
    .expect("digest");
    assert!(
        text.contains("#21 P- mkinney · fix: pr 21 · waits: safety (diff not read)\n"),
        "{text}"
    );
}

#[test]
fn the_list_limit_counts_the_drafts_too() {
    let mut list: Vec<Value> = (1..=1000).map(|n| pr_json(n, &["docs/a.md"])).collect();
    list[0]["isDraft"] = json!(true);
    let text = digest_of(Value::Array(list), |_| None).expect("digest");
    assert!(
        text.contains("note: GitHub gave 1000 PRs, the limit; the list can be cut"),
        "{text}"
    );
}

#[test]
fn a_line_for_the_head_that_is_not_a_merge_decision_keeps_the_pr_listed() {
    let line = |decision: &str| {
        json!({"a": "NeoTech", "b": format!("Maintainer: #22 · {HEAD} · {decision} · \"Yes, build and review (Recommended)\" · 2026-12-05T23:09Z"), "u": "u", "t": "2026-12-05T23:09:00Z"}).to_string()
    };
    let review = json!({"a": "qsmits", "b": format!("<!-- pr-reviewer: {HEAD} -->\nAgent: r1 · qsmits\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"), "u": "https://x/r1", "s": "COMMENTED", "t": "2026-12-05T22:00:00Z"}).to_string();
    let safety = Value::Array(vec![pr_json(22, &["crates/sim/a.rs"])]);
    let build = line("build and review");
    let text = digest_of(safety.clone(), |j| {
        j.contains("issues/22/comments")
            .then(|| Ok(format!("{build}\n{review}\n")))
    })
    .expect("digest");
    assert!(text.contains("1 open PRs wait"), "{text}");
    assert!(
        text.contains("his word for this head (not a merge decision): \"build and review\""),
        "{text}"
    );
    assert!(text.contains("REVIEWED #22"), "{text}");
    assert!(text.contains(" · MERGEABLE · CI unknown"), "{text}");
    let merge = line("merge");
    let text = digest_of(safety, |j| {
        j.contains("issues/22/comments").then(|| Ok(merge.clone()))
    })
    .expect("digest");
    assert!(text.contains("0 open PRs wait"), "{text}");
    assert!(
        text.contains("1 more PRs have a Maintainer: line with a merge decision"),
        "{text}"
    );
}

#[test]
fn only_a_failed_rules_read_is_an_error_not_the_profile() {
    let result = digest_of(Value::Array(vec![pr_json(23, &["docs/a.md"])]), |j| {
        j.contains("digest.toml")
            .then(|| Err(CoorError::Transport("gh: Server Error (HTTP 500)".into())))
    });
    assert!(matches!(result, Err(CoorError::Transport(_))), "{result:?}");
}
