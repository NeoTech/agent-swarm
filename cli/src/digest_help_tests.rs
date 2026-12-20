//! Unit tests for `coor digest --help-wanted` (NeoTech/agent-swarm#529): first review, audit, idle takeover [N, M], skip/hold rules, caller independence, and lease claims.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{json, Value};

use super::*;
use crate::digest::{parse, run_with};
use crate::digest_eval::{Ci, Note, Pr};
use crate::digest_rules::camcraft;

const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
const OLD: &str = "85a1a6c7ed4bb7e9a3a7b6e1c3c87e3fbd11a0d2";
/// 2026-12-20T12:00:00Z
const NOW: i64 = 1_797_768_000;

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|w| w.to_string()).collect()
}

fn pr_item(number: u64, author: &str, agent: Option<&str>) -> Pr {
    Pr {
        number,
        title: format!("fix: pr {number}"),
        author: author.into(),
        draft: false,
        head: HEAD.into(),
        head_ref_name: format!("issue/{number}-fix"),
        mergeable: "MERGEABLE".into(),
        labels: vec!["P3".into()],
        created_at: NOW - 10 * 3600,
        updated_at: NOW - 4 * 3600,
        last_commit_at: Some(NOW - 4 * 3600),
        body: agent
            .map(|a| format!("Fixes #{number}\nAgent: {a} · {author}"))
            .unwrap_or_else(|| format!("Fixes #{number}")),
        files: vec!["cli/src/lib.rs".into()],
        ci: Ci::Pass,
        linked: vec![number],
    }
}

fn review_note(author: &str, agent: &str, sha: &str, at: i64) -> Note {
    Note {
        author: author.into(),
        body: format!(
            "<!-- pr-reviewer: {sha} -->\nAgent: {agent} · {author}\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\nReady"
        ),
        url: format!("https://x/r/{agent}"),
        state: "COMMENTED".into(),
        at,
    }
}

fn audit_note(author: &str, agent: Option<&str>, sha: &str, at: i64) -> Note {
    let agent_line = agent
        .map(|a| format!("\nAgent: {a} · {author}"))
        .unwrap_or_default();
    Note {
        author: author.into(),
        body: format!("<!-- review-audit: {sha} -->{agent_line}\nVerified."),
        url: format!("https://x/a/{at}"),
        state: "COMMENTED".into(),
        at,
    }
}

fn collabs() -> Vec<String> {
    vec!["mkinney".into(), "qsmits".into(), "NeoTech".into()]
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
fn classifies_review_audit_and_takeover_and_enforces_skip_and_idle_rules() {
    let rules = camcraft().expect("camcraft");
    let labels = HashMap::new();
    let caller = CallerIdentity {
        agent: Some("uma-agy".into()),
        account: Some("mkinney".into()),
    };

    // 1. Needs first review (no counted review on current head).
    let needs_rev = evaluate_candidate(
        pr_item(10, "mkinney", Some("m3-writer")),
        &[review_note("qsmits", "q1-rev", OLD, NOW - 7200)],
        &rules,
        &collabs(),
        &labels,
        &caller,
        &WantedFilter::default(),
        false,
        NOW,
    )
    .expect("eval")
    .expect("review candidate");
    assert_eq!(needs_rev.kind, HelpKind::Review);

    // 2. Counted review present, no audit on current head -> needs audit.
    let needs_audit = evaluate_candidate(
        pr_item(11, "mkinney", Some("m3-writer")),
        &[
            review_note("qsmits", "q1-rev", HEAD, NOW - 3600),
            audit_note("NeoTech", Some("n1-aud"), OLD, NOW - 7200),
        ],
        &rules,
        &collabs(),
        &labels,
        &caller,
        &WantedFilter::default(),
        false,
        NOW,
    )
    .expect("eval")
    .expect("audit candidate");
    assert_eq!(needs_audit.kind, HelpKind::Audit);

    // An audit by the author or reviewer does not count.
    for fake_auditor in ["m3-writer", "q1-rev"] {
        let still_needs = evaluate_candidate(
            pr_item(11, "mkinney", Some("m3-writer")),
            &[
                review_note("qsmits", "q1-rev", HEAD, NOW - 3600),
                audit_note("mkinney", Some(fake_auditor), HEAD, NOW - 1800),
            ],
            &rules,
            &collabs(),
            &labels,
            &caller,
            &WantedFilter::default(),
            false,
            NOW,
        )
        .expect("eval");
        assert!(still_needs.is_some(), "{fake_auditor} must not self-audit");
    }

    // Valid independent collaborator audit clears it.
    let audited = evaluate_candidate(
        pr_item(11, "mkinney", Some("m3-writer")),
        &[
            review_note("qsmits", "q1-rev", HEAD, NOW - 3600),
            audit_note("NeoTech", Some("n1-aud"), HEAD, NOW - 1800),
        ],
        &rules,
        &collabs(),
        &labels,
        &caller,
        &WantedFilter::default(),
        false,
        NOW,
    )
    .expect("eval");
    assert_eq!(audited, None);

    // 3. Takeover: conflict or rework label idle between N=2 and M=6 hours.
    let mut conflicting = pr_item(12, "qsmits", Some("q1-writer"));
    conflicting.mergeable = "CONFLICTING".into();
    conflicting.last_commit_at = Some(NOW - 3 * 3600);
    // A reviewer comment 10 minutes ago does not reset author idle time.
    let rev_comment = review_note("mkinney", "m3-rev", HEAD, NOW - 600);
    let filter_2_6 = WantedFilter {
        kinds: vec![],
        idle_min_hours: Some(2),
        idle_max_hours: Some(6),
    };
    let takeover = evaluate_candidate(
        conflicting.clone(),
        &[rev_comment],
        &rules,
        &collabs(),
        &labels,
        &caller,
        &filter_2_6,
        false,
        NOW,
    )
    .expect("eval")
    .expect("takeover in [2, 6]h");
    assert_eq!(takeover.kind, HelpKind::Takeover);

    // Too fresh (< 2h) or too old (> 6h) excluded by [N, M].
    conflicting.last_commit_at = Some(NOW - 3600);
    assert_eq!(
        evaluate_candidate(
            conflicting.clone(),
            &[],
            &rules,
            &collabs(),
            &labels,
            &caller,
            &filter_2_6,
            false,
            NOW,
        )
        .expect("eval"),
        None
    );
    conflicting.last_commit_at = Some(NOW - 7 * 3600);
    assert_eq!(
        evaluate_candidate(
            conflicting.clone(),
            &[],
            &rules,
            &collabs(),
            &labels,
            &caller,
            &filter_2_6,
            false,
            NOW,
        )
        .expect("eval"),
        None
    );

    // Rework label also qualifies when idle, except on release/* branches.
    let mut rework = pr_item(13, "qsmits", Some("q1-writer"));
    rework.labels.push("needs-rework".into());
    rework.last_commit_at = Some(NOW - 4 * 3600);
    assert_eq!(
        evaluate_candidate(
            rework.clone(),
            &[],
            &rules,
            &collabs(),
            &labels,
            &caller,
            &filter_2_6,
            false,
            NOW,
        )
        .expect("eval")
        .map(|e| e.kind),
        Some(HelpKind::Takeover)
    );
    rework.head_ref_name = "release/v1.2".into();
    assert_eq!(
        evaluate_candidate(
            rework,
            &[],
            &rules,
            &collabs(),
            &labels,
            &caller,
            &filter_2_6,
            false,
            NOW,
        )
        .expect("eval"),
        None
    );
}

#[test]
fn skips_held_blocked_merged_and_own_work() {
    let rules = camcraft().expect("camcraft");
    let labels = HashMap::new();
    let caller = CallerIdentity {
        agent: Some("uma-agy".into()),
        account: Some("mkinney".into()),
    };

    // Wait / skip labels and drafts are skipped.
    for label in ["blocked", "P?", "needs-maintainer", "held-for-merge"] {
        let mut pr = pr_item(20, "qsmits", Some("q1-w"));
        pr.labels.push(label.into());
        assert_eq!(
            evaluate_candidate(
                pr,
                &[],
                &rules,
                &collabs(),
                &labels,
                &caller,
                &WantedFilter::default(),
                false,
                NOW,
            )
            .expect("eval"),
            None,
            "{label} should skip"
        );
    }

    // Maintainer merge decision on current head skips.
    let merge_word = Note {
        author: "NeoTech".into(),
        body: format!("Maintainer: #21 · {HEAD} · merge · \"yes\" · 2026-12-20"),
        url: "https://x/m".into(),
        state: String::new(),
        at: NOW - 100,
    };
    assert_eq!(
        evaluate_candidate(
            pr_item(21, "qsmits", Some("q1-w")),
            &[merge_word],
            &rules,
            &collabs(),
            &labels,
            &caller,
            &WantedFilter::default(),
            false,
            NOW,
        )
        .expect("eval"),
        None
    );

    // Caller skips own PR and cannot audit own counted review.
    assert_eq!(
        evaluate_candidate(
            pr_item(22, "mkinney", Some("uma-agy")),
            &[],
            &rules,
            &collabs(),
            &labels,
            &caller,
            &WantedFilter::default(),
            false,
            NOW,
        )
        .expect("eval"),
        None
    );
    assert_eq!(
        evaluate_candidate(
            pr_item(23, "qsmits", Some("q1-w")),
            &[review_note("mkinney", "uma-agy", HEAD, NOW - 1000)],
            &rules,
            &collabs(),
            &labels,
            &caller,
            &WantedFilter::default(),
            false,
            NOW,
        )
        .expect("eval"),
        None
    );

    // P1 PR needs 2 counted reviews; once it has 2, it needs no audit.
    let mut p1 = pr_item(24, "qsmits", Some("q1-w"));
    p1.labels = vec!["P1".into()];
    let r1 = review_note("mkinney", "rev-1", HEAD, NOW - 2000);
    let r2 = review_note("NeoTech", "rev-2", HEAD, NOW - 1000);
    assert_eq!(
        evaluate_candidate(
            p1.clone(),
            std::slice::from_ref(&r1),
            &rules,
            &collabs(),
            &labels,
            &caller,
            &WantedFilter::default(),
            false,
            NOW,
        )
        .expect("eval")
        .map(|e| e.kind),
        Some(HelpKind::Review)
    );
    assert_eq!(
        evaluate_candidate(
            p1,
            &[r1, r2],
            &rules,
            &collabs(),
            &labels,
            &caller,
            &WantedFilter::default(),
            false,
            NOW,
        )
        .expect("eval"),
        None
    );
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
        counted: vec![],
        needed: 1,
        idle_secs: 7200,
        reason: "CONFLICTING, idle 2h".into(),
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
            "body": "Agent: q1 · qsmits", "files": [], "statusCheckRollup": [],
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
