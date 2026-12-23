//! Tests of the front of `coor digest --help-wanted` through a whole run with a fake gh (NeoTech/agent-swarm#588, review of PR #591 at 33f7985b): a closed linked issue, a linked open PR, the audit of each safety floor path, an empty release label.

use serde_json::{json, Value};

use crate::digest::run_with;
use crate::digest_rules::{camcraft, parse};
use crate::error::CoorError;

const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
const NOW: i64 = 1_797_768_000;

fn pr(number: u64, file: &str, issue: Option<u64>) -> Value {
    let linked: Vec<Value> = issue
        .iter()
        .map(|n| json!({"number": n, "repository": {"name": "Camcraft", "owner": {"login": "NeoTech"}}}))
        .collect();
    json!({
        "number": number, "title": format!("fix: pr {number}"), "author": {"login": "qsmits"},
        "isDraft": false, "headRefOid": HEAD, "headRefName": format!("issue/{number}-a"),
        "mergeable": "MERGEABLE", "labels": [{"name": "P3"}],
        "createdAt": "2026-12-20T05:00:00Z", "updatedAt": "2026-12-20T06:00:00Z",
        "body": "Agent: q1 · qsmits", "files": [{"path": file}], "statusCheckRollup": [],
        "closingIssuesReferences": linked
    })
}

/// A run of `--help-wanted` for the agent `uma-agy`: `[pr, kind, reason]`
/// of each candidate. `reviewed` gives each PR a clean review of its head.
fn candidates(list: &Value, reviewed: bool) -> Vec<(u64, String, String)> {
    let review = json!({
        "a": "mkinney", "u": "https://x/r", "s": "COMMENTED", "t": "2026-12-20T07:00:00Z",
        "b": format!("<!-- pr-reviewer: {HEAD} -->\nAgent: m1-rev · mkinney\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT")
    })
    .to_string();
    let cutlist = json!([{"name": "cutlist"}]);
    let gh = |args: &[String]| -> Result<String, CoorError> {
        let joined = args.join(" ");
        Ok(match joined.as_str() {
            s if s.contains("digest.toml") => return Err(CoorError::Transport("HTTP 404".into())),
            s if s.starts_with("pr list") => list.to_string(),
            s if s.contains("/collaborators") => "mkinney\nqsmits\nNeoTech\n".into(),
            // Issue 8 is open and in the list. Issue 9 is open and outside
            // the list. Issue 7 is closed. Number 5 is an open PR, which
            // `gh issue view` also answers (#600). Each has the release label.
            s if s.starts_with("issue list") => {
                json!([{"number": 8, "labels": cutlist}]).to_string()
            }
            s if s.starts_with("issue view 7 ") => {
                json!({"labels": cutlist, "state": "CLOSED"}).to_string()
            }
            s if s.starts_with("issue view 9 ") => {
                let url = "https://github.com/NeoTech/Camcraft/issues/9";
                json!({"labels": cutlist, "state": "OPEN", "url": url}).to_string()
            }
            s if s.starts_with("issue view 5 ") => {
                let url = "https://github.com/NeoTech/Camcraft/pull/5";
                json!({"labels": cutlist, "state": "OPEN", "url": url}).to_string()
            }
            s if s.starts_with("issue view 6 ") => json!({"labels": cutlist}).to_string(),
            s if s.contains("/reviews") && reviewed => review.clone(),
            s if s.starts_with("pr diff") => "+ok\n".into(),
            _ => String::new(),
        })
    };
    let args: Vec<String> = [
        "--help-wanted",
        "--agent",
        "uma-agy",
        "--jq",
        "[.candidates[] | [.pr, .kind, .reason]]",
    ]
    .iter()
    .map(|w| w.to_string())
    .collect();
    let text = run_with(&args, &gh, NOW).expect("run");
    let rows: Vec<(u64, String, String)> = serde_json::from_str(text.trim()).expect("rows");
    rows
}

#[test]
fn a_closed_linked_issue_or_a_linked_pr_with_the_release_label_puts_no_pr_in_front() {
    let list = json!([
        pr(41, "docs/a.md", Some(7)),
        pr(42, "docs/a.md", Some(8)),
        pr(43, "docs/a.md", Some(9)),
        pr(44, "docs/a.md", Some(6)),
        pr(45, "docs/a.md", Some(5)),
    ]);
    let rows = candidates(&list, false);
    let reason = |number: u64| {
        let row = rows.iter().find(|(pr, _, _)| *pr == number);
        row.map(|(_, _, reason)| reason.clone()).unwrap_or_default()
    };
    // Closed, or the state was not given: not on the release list.
    assert_eq!(reason(41), "reviews 0/1 at current head");
    assert_eq!(reason(44), "reviews 0/1 at current head");
    // An open PR is not an open issue (#600).
    assert_eq!(reason(45), "reviews 0/1 at current head");
    // Open, in the list of the open issues or read one by one.
    assert_eq!(reason(42), "release list; reviews 0/1 at current head");
    assert_eq!(reason(43), "release list; reviews 0/1 at current head");
    // The two PRs of the release list come first.
    let mut first: Vec<u64> = rows.iter().take(2).map(|(pr, _, _)| *pr).collect();
    first.sort_unstable();
    assert_eq!(first, [42, 43], "{rows:?}");
}

/// The built-in profile lists an audit only under the safety floor. Each
/// path of the safety floor of NeoTech/Camcraft docs/process/review.md
/// ("The class follows the diff" and "A safety PR is read from the diff")
/// keeps its audit, also `crates/geometry/src`, which is only in
/// `audit_paths`.
#[test]
fn a_reviewed_pr_on_each_safety_floor_path_is_listed_for_an_audit() {
    let rules = camcraft().expect("built-in profile");
    assert!(rules.audit_safety_only);
    let riders = rules.riders.as_ref().expect("riders table");
    let mut paths: Vec<String> = rules
        .safety_paths
        .iter()
        .chain(&riders.audit_paths)
        .cloned()
        .collect();
    // The two lists of review.md, written out: a path that leaves the
    // profile fails here.
    for path in [
        "crates/motion/",
        "crates/pathkernel/",
        "crates/sim/",
        "crates/post/",
        "crates/gcode/",
        "crates/cl/",
        "assets/posts/",
        "crates/motion/src",
        "crates/pathkernel/src",
        "crates/sim/src",
        "crates/post/src",
        "crates/cl/src",
        "crates/geometry/src",
    ] {
        assert!(
            paths.iter().any(|p| p == path),
            "{path} is not in the profile"
        );
    }
    paths.sort();
    paths.dedup();
    let file = |path: &str| format!("{}/x.rs", path.trim_end_matches('/'));
    let mut list: Vec<Value> = paths
        .iter()
        .enumerate()
        .map(|(at, path)| pr(100 + at as u64, &file(path), None))
        .collect();
    list.push(pr(99, "crates/ui/src/x.rs", None));
    let rows = candidates(&Value::Array(list), true);
    for (at, path) in paths.iter().enumerate() {
        let number = 100 + at as u64;
        let kind = rows
            .iter()
            .find(|(pr, _, _)| *pr == number)
            .map(|(_, kind, _)| kind.as_str());
        assert_eq!(kind, Some("audit"), "{path}: {rows:?}");
    }
    // A reviewed PR outside the safety floor is not listed.
    assert!(!rows.iter().any(|(pr, _, _)| *pr == 99), "{rows:?}");
}

#[test]
fn an_empty_text_in_release_labels_is_refused() {
    let text = include_str!("../../schema/digest-camcraft.toml");
    assert!(parse(text, "test").is_ok());
    let empty = text.replace(
        "release_labels = [\"cut-list\", \"cutlist\"]",
        "release_labels = [\"cut-list\", \" \"]",
    );
    assert_ne!(empty, text);
    let err = parse(&empty, "test").expect_err("an empty label");
    assert!(
        err.to_string()
            .contains("empty path, word, label or decision"),
        "{err}"
    );
}
