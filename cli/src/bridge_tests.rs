//! Tests of `coor bridge github` (NeoTech/agent-swarm#202): the options, the claim rules (live, stale, withdrawn, released), the lease steps, and one pass against a fake `gh` and a fake broker.

use std::cell::RefCell;
use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::*;
use crate::bridge_plan::{actions, holds, parse_held, Held, Hold, Why};
use crate::claim::{Sign, Signs};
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
    let issues = parse_issues(&list.to_string()).unwrap();
    let prs = crate::claim::parse_prs(&prs.to_string()).unwrap();
    holds(&rules(), &issues, &prs, &words(skip), now(), &mut |_| {
        signs.clone()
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
            parsed.repo.as_deref(),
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
    }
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
    assert!(parse_held(&json!({})).is_err());
}

/// A fake `gh` and a fake broker that record each call.
struct Fake {
    issues: Value,
    prs: Value,
    leases: Value,
    answers: RefCell<Vec<Result<Value, CoorError>>>,
    gh_calls: RefCell<Vec<Vec<String>>>,
    posts: RefCell<Vec<Value>>,
}

impl Fake {
    fn pass(&self, dry_run: bool) -> Result<Vec<String>, CoorError> {
        let gh = |args: Vec<String>| -> Result<String, CoorError> {
            self.gh_calls.borrow_mut().push(args.clone());
            match args[0].as_str() {
                "issue" => Ok(self.issues.to_string()),
                "pr" => Ok(self.prs.to_string()),
                _ => Err(CoorError::Transport("no branch read in this test".into())),
            }
        };
        let list = || Ok(self.leases.clone());
        let post = |body: &Value| {
            self.posts.borrow_mut().push(body.clone());
            let mut answers = self.answers.borrow_mut();
            if answers.is_empty() {
                Ok(json!({}))
            } else {
                answers.remove(0)
            }
        };
        let ends = Ends {
            gh: &gh,
            list: &list,
            post: &post,
        };
        pass("a/b", &rules(), &[], now(), dry_run, &ends)
    }
}

fn fake(answers: Vec<Result<Value, CoorError>>) -> Fake {
    Fake {
        issues: json!([
            issue(7, vec![comment("sam", "NONE", "/claim", ONE_DAY_AGO)]),
            issue(8, vec![comment("kim", "NONE", "/claim", ONE_DAY_AGO)]),
        ]),
        prs: json!([pr(70, "sam", "sam/fix-7", "Fixes #7")]),
        leases: json!({"leases": [{"key": "issue:9", "holder": "github:lee"}]}),
        answers: RefCell::new(answers),
        gh_calls: RefCell::new(Vec::new()),
        posts: RefCell::new(Vec::new()),
    }
}

#[test]
fn one_pass_with_a_fake_gh_and_broker_releases_then_takes() {
    let fake = fake(vec![]);
    let lines = fake.pass(false).unwrap();
    let posts = fake.posts.borrow();
    assert_eq!(
        *posts,
        vec![
            json!({"op": "release", "key": "issue:9", "holder": "github:lee", "reason": "the issue is closed"}),
            json!({"op": "take", "key": "issue:7", "holder": "github:sam", "pr": 70, "branch": "sam/fix-7"}),
            json!({"op": "take", "key": "issue:8", "holder": "github:kim", "pr": null, "branch": null}),
        ]
    );
    assert_eq!(
        lines.last().unwrap(),
        "bridge github a/b: 2 live claims, 2 held, 1 released, 0 refused"
    );
    // Two reads of GitHub: the issues and the pull requests. No argument names a token.
    let calls = fake.gh_calls.borrow();
    assert_eq!(
        (calls[0][0].as_str(), calls[1][0].as_str()),
        ("issue", "pr")
    );
    assert!(calls[1].last().unwrap().starts_with("number,"));
    assert!(!calls
        .iter()
        .flatten()
        .any(|w| w.to_lowercase().contains("token")));
}

#[test]
fn a_dry_run_changes_nothing_and_a_held_issue_is_reported_not_fought() {
    let fake1 = fake(vec![]);
    let lines = fake1.pass(true).unwrap();
    assert!(fake1.posts.borrow().is_empty());
    assert!(lines.iter().filter(|l| l.starts_with("would ")).count() == 3);
    let held = CoorError::Refused {
        status: 409,
        code: "lease_held".into(),
        message: "m5-worker-1 holds issue:7 until 2026-12-01T12:15:00Z".into(),
    };
    let fake2 = fake(vec![Ok(json!({})), Err(held)]);
    let lines = fake2.pass(false).unwrap();
    assert!(lines
        .iter()
        .any(|l| l.starts_with("hold issue:7")
            && l.contains("refused (lease_held: m5-worker-1 holds")));
    assert!(lines
        .last()
        .unwrap()
        .ends_with("1 held, 1 released, 1 refused"));
    // A broker that cannot be reached ends the pass with the error.
    let fake3 = fake(vec![Err(CoorError::BrokerUnreachable("down".into()))]);
    assert!(fake3.pass(false).unwrap_err().is_transient());
}
