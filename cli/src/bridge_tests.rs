//! Tests of `coor bridge github` (NeoTech/agent-swarm#202): the options, the claim rules (live, stale, withdrawn, released), the lease steps, and one pass against a fake `gh` and a fake broker.

use std::cell::RefCell;
use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::*;
use crate::bridge_plan::{actions, holds, parse_held, Held, Hold, Why};
use crate::claim::{Sign, Signs};
use crate::claim_signs::Live;
use crate::pick_issue::{parse_issues, parse_time};

const NOW: &str = "2026-12-01T12:00:00Z";
const ONE_DAY_AGO: &str = "2026-11-30T12:00:00Z";
const THREE_DAYS_AGO: &str = "2026-11-28T12:00:00Z";

fn now() -> i64 {
    parse_time(NOW).unwrap()
}

fn rules() -> ClaimRules {
    PickRules::builtin().unwrap().claims
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| w.to_string()).collect()
}

fn comment(login: &str, association: &str, body: &str, at: &str) -> Value {
    json!({"author": {"login": login}, "authorAssociation": association, "body": body, "createdAt": at})
}

fn issue(number: u64, comments: Vec<Value>) -> Value {
    json!({"number": number, "createdAt": "2026-11-01T00:00:00Z", "labels": [], "comments": comments})
}

fn pr(number: u64, login: &str, head: &str, body: &str) -> Value {
    json!({"number": number, "author": {"login": login}, "headRefName": head, "title": "t", "body": body})
}

fn plan(list: Value, prs: Value, skip: &[&str], signs: Signs) -> Vec<Hold> {
    plan_live(list, prs, skip, signs, Live::new())
}

fn plan_live(list: Value, prs: Value, skip: &[&str], signs: Signs, live: Live) -> Vec<Hold> {
    let issues = parse_issues(&list.to_string()).unwrap();
    let prs = crate::claim::parse_prs(&prs.to_string()).unwrap();
    holds(&rules(), &issues, &prs, &words(skip), now(), &mut |_| {
        (signs.clone(), live.clone())
    })
}

#[test]
fn the_options() {
    let parsed = parse(&words(&[
        "github",
        "--repo",
        "a/b",
        "--once",
        "--interval",
        "60",
    ]))
    .unwrap();
    assert_eq!(
        (
            parsed.repo.as_ref().map(Channel::as_str),
            parsed.once,
            parsed.dry_run,
            parsed.interval
        ),
        (Some("a/b"), true, false, 60)
    );
    let parsed = parse(&words(&[
        "github",
        "--dry-run",
        "--skip-login",
        "Sam",
        "--skip-login=kim",
    ]))
    .unwrap();
    assert_eq!(
        (parsed.dry_run, parsed.interval, parsed.skip),
        (true, 300, words(&["sam", "kim"]))
    );
    assert!(parse(&words(&["--help"])).unwrap().help);
    for bad in [
        &[][..],
        &["gitlab"],
        &["github", "extra"],
        &["github", "--repo", "a"],
        &["github", "--repo", "a/b", "--repo", "a/b"],
        &["github", "--interval", "59"],
        &["github", "--interval", "601"],
        &["github", "--interval", "x"],
        &["github", "--skip-login", "a b"],
        &["github", "--once=yes"],
        &["github", "--frobnicate"],
    ] {
        let err = parse(&words(bad)).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{bad:?}");
    }
}

/// A token-shaped `--repo` is refused before it reaches the `gh` argv or the
/// output, and the error does not repeat it (#237).
#[test]
fn a_token_shaped_repo_is_refused() {
    let coor = format!("coor1.{}.{}", "0123456789abcdef", "A".repeat(43));
    let github = format!("gho_{}", "a1".repeat(18));
    for value in [
        format!("o/{coor}"),
        format!("o/{github}"),
        format!("o/x-{github}"),
        "o/..".to_string(),
        "-o/r".to_string(),
    ] {
        for args in [
            words(&["github", "--repo", &value]),
            words(&["github", &format!("--repo={value}")]),
        ] {
            let err = parse(&args).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{value}");
            let text = err.to_string();
            assert!(!text.contains("coor1.") && !text.contains("gho_"), "{text}");
        }
    }
    assert!(parse(&words(&["github", "--repo", "o/gho_short"])).is_ok());
}

#[test]
fn a_live_claim_comment_of_an_outside_contributor_is_held() {
    let list = json!([
        issue(
            1,
            vec![comment("Sam", "NONE", "/claim I take this", ONE_DAY_AGO)]
        ),
        issue(
            2,
            vec![comment(
                "kim",
                "CONTRIBUTOR",
                "claimed: kim · plan: fix",
                ONE_DAY_AGO
            )]
        ),
        // A collaborator can set the label: the label is the record, and the collaborator uses coor.
        issue(
            3,
            vec![comment(
                "lead",
                "COLLABORATOR",
                "claimed: lead-agent · plan",
                ONE_DAY_AGO
            )]
        ),
        issue(
            4,
            vec![comment(
                "sam",
                "NONE",
                "a question, not a claim",
                ONE_DAY_AGO
            )]
        ),
    ]);
    let found = plan(list, json!([]), &[], Signs::new());
    assert_eq!(
        found
            .iter()
            .map(|h| (h.issue, h.holder(), h.why))
            .collect::<Vec<_>>(),
        vec![
            (1, "github:sam".to_string(), Why::Comment),
            (2, "github:kim".to_string(), Why::Comment)
        ]
    );
}

#[test]
fn a_withdrawn_or_released_claim_ends_and_a_new_claim_starts_again() {
    let list = json!([
        issue(
            1,
            vec![
                comment("sam", "NONE", "/claim", THREE_DAYS_AGO),
                comment("sam", "NONE", "unclaim, no time", ONE_DAY_AGO),
            ]
        ),
        issue(
            2,
            vec![
                comment("sam", "NONE", "/claim", THREE_DAYS_AGO),
                comment(
                    "lead",
                    "OWNER",
                    "claim by @sam released (stale: ...)",
                    ONE_DAY_AGO
                ),
            ]
        ),
        issue(
            3,
            vec![
                comment("sam", "NONE", "/claim", THREE_DAYS_AGO),
                comment("sam", "NONE", "claim withdrawn", THREE_DAYS_AGO),
                comment("sam", "NONE", "claimed: again", ONE_DAY_AGO),
            ]
        ),
    ]);
    let found = plan(list, json!([]), &[], Signs::new());
    assert_eq!(found.iter().map(|h| h.issue).collect::<Vec<_>>(), vec![3]);
}

#[test]
fn an_old_claim_lives_by_its_pull_request_or_branch_and_else_is_stale() {
    let old = |n| issue(n, vec![comment("sam", "NONE", "/claim", THREE_DAYS_AGO)]);
    let list = json!([old(1), old(2), old(3), old(4)]);
    // Issue 1 has an open pull request of the claimant: held, with the link.
    let prs = json!([
        pr(41, "Sam", "sam/fix", "Fixes #1"),
        pr(42, "other", "x", "Fixes #2")
    ]);
    let signs = Signs::from([(2, Sign::Branch), (3, Sign::Stale)]);
    let found = plan(list, prs, &[], signs);
    let shown: Vec<_> = found
        .iter()
        .map(|h| (h.issue, h.why, h.pr, h.branch.clone()))
        .collect();
    assert_eq!(
        shown,
        vec![
            (1, Why::OpenPr, Some(41), Some("sam/fix".to_string())),
            (2, Why::Branch, None, None),
            // Issue 4 was not read: it is held as live, the safe side.
            (4, Why::NotRead, None, None),
        ]
    );
}

#[test]
fn an_old_claim_is_held_for_the_claimant_whose_own_branch_is_live() {
    const FIVE_DAYS_AGO: &str = "2026-11-26T12:00:00Z";
    let both = |n| {
        issue(
            n,
            vec![
                comment("alice", "NONE", "/claim", FIVE_DAYS_AGO),
                comment("bob", "NONE", "/claim", THREE_DAYS_AGO),
            ],
        )
    };
    let list = json!([both(1), both(2), both(3)]);
    // 1: bob's branch is live, alice's is stale. 2: the reader names no claimant.
    // 3: not read. Only a live sign moves the hold off the earliest claimant.
    let signs = Signs::from([(1, Sign::Branch), (2, Sign::Branch)]);
    let live = Live::from([(1, "bob".to_string())]);
    let found = plan_live(list, json!([]), &[], signs, live);
    let shown: Vec<_> = found.iter().map(|h| (h.issue, h.holder(), h.why)).collect();
    assert_eq!(
        shown,
        vec![
            (1, "github:bob".to_string(), Why::Branch),
            (2, "github:alice".to_string(), Why::Branch),
            (3, "github:alice".to_string(), Why::NotRead),
        ]
    );
}

#[test]
fn the_earliest_live_claim_wins_and_a_skipped_login_is_not_mirrored() {
    let list = json!([
        issue(
            1,
            vec![
                comment("kim", "NONE", "/claim", "2026-11-30T10:00:00Z"),
                comment("sam", "NONE", "/claim", "2026-11-30T11:00:00Z"),
            ]
        ),
        issue(2, vec![comment("dev", "NONE", "/claim", ONE_DAY_AGO)]),
        issue(3, vec![comment("bot[bot]", "NONE", "/claim", ONE_DAY_AGO)]),
    ]);
    let prs = json!([
        pr(50, "kim", "issue/1-a", ""),
        pr(49, "kim", "kim/1-b", "see #1")
    ]);
    let found = plan(list, prs, &["dev"], Signs::new());
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].holder(), found[0].pr, found[0].branch.as_deref()),
        ("github:kim".to_string(), Some(49), Some("kim/1-b"))
    );
}

fn held(issue: u64, holder: &str) -> Held {
    Held {
        issue,
        holder: holder.into(),
        pr: None,
        branch: None,
    }
}

#[test]
fn a_cut_pull_request_list_keeps_the_link_of_the_same_holder_only() {
    let hold = |issue, login: &str, pr: Option<u64>| Hold {
        issue,
        login: login.into(),
        pr,
        branch: pr.map(|n| format!("{login}/{n}")),
        why: Why::Comment,
    };
    let linked = |issue, holder: &str, pr: u64, branch: &str| Held {
        pr: Some(pr),
        branch: Some(branch.into()),
        ..held(issue, holder)
    };
    let mut wanted = vec![
        hold(1, "sam", None),
        hold(2, "kim", Some(20)),
        hold(3, "lee", None),
    ];
    let have = vec![
        linked(1, "github:sam", 10, "sam/fix"),
        linked(2, "github:kim", 21, "kim/old"),
        linked(3, "github:other", 30, "other/fix"),
    ];
    bridge_plan::keep_links(&mut wanted, &have);
    let links: Vec<_> = wanted.iter().map(|h| (h.pr, h.branch.clone())).collect();
    assert_eq!(
        links,
        vec![
            // No pull request in the list: the stored link stays.
            (Some(10), Some("sam/fix".to_string())),
            // A pull request in the list: it is the link.
            (Some(20), Some("kim/20".to_string())),
            // A lease of a different holder gives no link.
            (None, None),
        ]
    );
}

#[test]
fn the_steps_release_ended_closed_and_moved_claims_first() {
    let hold = |issue, login: &str| Hold {
        issue,
        login: login.into(),
        pr: None,
        branch: None,
        why: Why::Comment,
    };
    let wanted = vec![hold(1, "sam"), hold(2, "kim")];
    let have = vec![
        held(1, "github:sam"),
        held(2, "github:lee"),
        held(3, "github:sam"),
        held(4, "github:x"),
    ];
    let open = BTreeSet::from([1, 2, 3]);
    let steps = actions(&wanted, &have, &open, true);
    let text: Vec<String> = steps.iter().map(bridge_plan::describe).collect();
    assert_eq!(
        text,
        vec![
            "release issue:2 of github:lee: an earlier live claim of a different contributor holds the issue",
            "release issue:3 of github:sam: the claim ended: withdrawn, released or stale",
            "release issue:4 of github:x: the issue is closed",
            "hold issue:1 for github:sam: a comment in the last 48 h",
            "hold issue:2 for github:kim: a comment in the last 48 h",
        ]
    );
    // A cut issue list cannot prove that issue 4 is closed: its lease stays.
    assert_eq!(actions(&wanted, &have, &open, false).len(), 4);
}

#[test]
fn the_lease_list_gives_only_github_issue_leases() {
    let list = json!({"leases": [
        {"key": "issue:7", "holder": "github:sam"},
        {"key": "issue:8", "holder": "m5-worker-1"},
        {"key": "review", "holder": "github:sam"},
        {"key": "coordinator:main", "holder": "lead"},
    ]});
    assert_eq!(parse_held(&list).unwrap(), vec![held(7, "github:sam")]);
    let linked = json!({"leases": [{"key": "issue:7", "holder": "github:sam", "pr": 70, "branch": "sam/fix-7"}]});
    assert_eq!(
        parse_held(&linked).unwrap(),
        vec![Held {
            pr: Some(70),
            branch: Some("sam/fix-7".into()),
            ..held(7, "github:sam")
        }]
    );
    assert!(parse_held(&json!({})).is_err());
}

#[path = "bridge_pass_tests.rs"]
mod pass_tests;
