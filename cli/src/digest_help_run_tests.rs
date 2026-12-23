//! Unit tests for the command side of `coor digest --help-wanted` (NeoTech/agent-swarm#529): the options, the broker claims and a run with a fake gh.

use std::sync::Mutex;

use serde_json::{json, Value};

use super::tests::{pr_item, HEAD, NOW};
use super::*;
use crate::digest::{parse, run_with};

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|w| w.to_string()).collect()
}

#[test]
fn parses_and_rejects_bad_help_wanted_options() {
    let ok = parse(&s(&[
        "--help-wanted",
        "--kind",
        "review,audit",
        "--idle-min",
        "1",
        "--idle-max",
        "48",
        "--agent",
        "uma-agy",
        "--account",
        "mkinney",
        "--json",
    ]))
    .expect("valid args");
    assert!(ok.help_wanted);
    assert_eq!(ok.kinds, vec![HelpKind::Review, HelpKind::Audit]);
    assert_eq!((ok.idle_min_hours, ok.idle_max_hours), (Some(1), Some(48)));

    for bad in [
        &["--take"][..],
        &["--kind", "review"][..],
        &["--mine", "--help-wanted"][..],
        &["--help-wanted", "--post", "10"][..],
        &["--help-wanted", "--take", "--jq", ".pr"][..],
        &["--help-wanted", "--idle-min", "5", "--idle-max", "2"][..],
        &["--help-wanted", "--kind", "merge"][..],
        &["--help-wanted", "--agent", "bad space"][..],
    ] {
        assert!(
            matches!(parse(&s(bad)), Err(CoorError::Usage(_))),
            "expected usage error for {bad:?}"
        );
    }
}

#[test]
fn broker_claims_filter_leased_prs_and_linked_issues() {
    let claims = BrokerClaims::parse(&json!({
        "leases": [
            {"key": "file:pr/10", "kind": "file", "pr": 10},
            {"key": "issue:500", "kind": "work", "pr": 11},
            {"key": "issue:12", "kind": "review"}
        ],
        "queue": {"entries": [{"kind": "review", "pr": 13}]}
    }))
    .expect("claims");

    let mut takeover = WantedEntry {
        pr: pr_item(14, "qsmits", Some("q1-w")),
        kind: HelpKind::Takeover,
        priority: Some(2),
        priority_label: Some("P3".into()),
        counted: vec![],
        needed: 1,
        idle_secs: 7200,
        reason: "CONFLICTING, idle 2h".into(),
        front: Default::default(),
    };
    takeover.pr.linked = vec![500];
    assert!(
        claims.blocks(&takeover),
        "linked issue lease blocks takeover"
    );

    let mut review_same_issue = takeover.clone();
    review_same_issue.kind = HelpKind::Review;
    assert!(
        !claims.blocks(&review_same_issue),
        "author's linked issue lease does not block review of PR 14"
    );

    for blocked_pr in [10, 11, 12, 13] {
        let mut e = review_same_issue.clone();
        e.pr.number = blocked_pr;
        assert!(claims.blocks(&e), "PR {blocked_pr} should be blocked");
    }
}

#[test]
fn runs_end_to_end_with_fake_gh_and_jq() {
    let calls = Mutex::new(Vec::new());
    let list = json!([
        {
            "number": 31, "title": "fix: needs review", "author": {"login": "qsmits"},
            "isDraft": false, "headRefOid": HEAD, "headRefName": "issue/1-a",
            "mergeable": "MERGEABLE", "labels": [{"name": "P3"}],
            "createdAt": "2026-12-20T05:00:00Z", "updatedAt": "2026-12-20T06:00:00Z",
            "body": "Agent: q1 · qsmits", "files": [], "statusCheckRollup": [],
            "closingIssuesReferences": [], "commits": [{"committedDate": "2026-12-20T06:00:00Z"}]
        },
        {
            "number": 32, "title": "fix: needs audit", "author": {"login": "qsmits"},
            "isDraft": false, "headRefOid": HEAD, "headRefName": "issue/2-b",
            "mergeable": "MERGEABLE", "labels": [{"name": "P2"}],
            "createdAt": "2026-12-20T04:00:00Z", "updatedAt": "2026-12-20T06:00:00Z",
            "body": "Agent: q1 · qsmits", "files": [{"path": "crates/post/src/a.rs"}], "statusCheckRollup": [],
            "closingIssuesReferences": [], "commits": []
        },
        {
            "number": 33, "title": "fix: blocked skip", "author": {"login": "qsmits"},
            "isDraft": false, "headRefOid": HEAD, "headRefName": "issue/3-c",
            "mergeable": "CONFLICTING", "labels": [{"name": "P1"}, {"name": "blocked"}],
            "createdAt": "2026-12-20T02:00:00Z", "updatedAt": "2026-12-20T03:00:00Z",
            "body": "Agent: q1 · qsmits", "files": [], "statusCheckRollup": [],
            "closingIssuesReferences": [], "commits": []
        }
    ]);
    let rev32 = json!({
        "a": "mkinney", "u": "https://x/r32", "s": "COMMENTED", "t": "2026-12-20T07:00:00Z",
        "b": format!("<!-- pr-reviewer: {HEAD} -->\nAgent: m1-rev · mkinney\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT")
    })
    .to_string();
    let gh = |args: &[String]| -> Result<String, CoorError> {
        calls.lock().expect("lock").push(args.join(" "));
        let j = args.join(" ");
        Ok(match j.as_str() {
            s if s.contains("digest.toml") => {
                return Err(CoorError::Transport("gh: HTTP 404".into()))
            }
            s if s.starts_with("pr list") => list.to_string(),
            s if s.contains("/collaborators") => "mkinney\nqsmits\nNeoTech\n".into(),
            s if s.starts_with("issue list") => "[]".into(),
            s if s.contains("pulls/32/reviews") => rev32.clone(),
            _ => String::new(),
        })
    };
    let text = run_with(&s(&["--help-wanted", "--agent", "uma-agy"]), &gh, NOW).expect("text");
    assert!(
        text.contains("2 open PRs of other authors need help: 1 audit, 1 review, 0 takeover"),
        "{text}"
    );
    assert!(text.contains("audit    #32 P2 qsmits"), "{text}");
    assert!(text.contains("review   #31 P3 qsmits"), "{text}");
    assert!(!text.contains("#33"), "{text}");

    let jq = run_with(
        &s(&[
            "--help-wanted",
            "--agent",
            "uma-agy",
            "--jq",
            "[.candidates[] | [.pr, .kind]]",
        ]),
        &gh,
        NOW,
    )
    .expect("jq");
    let v: Value = serde_json::from_str(jq.trim()).expect("json");
    assert_eq!(v, json!([[32, "audit"], [31, "review"]]));
}
