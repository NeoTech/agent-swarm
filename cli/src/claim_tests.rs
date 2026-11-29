//! Tests of the claim comment states and of the pull request and branch signs (NeoTech/Camcraft AGENTS.md "A claim must be live").

use super::*;
use crate::pick_rules::PickRules;
use serde_json::json;

const NOW: &str = "2026-11-29T12:00:00Z";
const RECENT: &str = "2026-11-28T12:00:01Z"; // 1 second inside the 48 hours
const OLD: &str = "2026-11-27T12:00:00Z"; // exactly 48 hours: not in the window

fn comment(author: &str, association: &str, body: &str, at: &str) -> Comment {
    Comment {
        author: author.into(),
        association: association.into(),
        start: body.to_lowercase(),
        created: parse_time(at),
    }
}

fn state(comments: &[Comment]) -> ClaimState {
    claim_state(
        &PickRules::builtin().unwrap().claims,
        comments,
        parse_time(NOW).unwrap(),
    )
}

fn old(names: &[&str]) -> ClaimState {
    ClaimState::Old(names.iter().map(|n| n.to_string()).collect())
}

#[test]
fn a_comment_of_the_claimant_in_the_window_keeps_the_claim_live() {
    assert_eq!(
        state(&[comment("sam", "NONE", "claimed: sam · plan: fix", RECENT)]),
        ClaimState::Live
    );
    assert_eq!(
        state(&[comment("sam", "CONTRIBUTOR", "/claim", RECENT)]),
        ClaimState::Live
    );
    // A later comment of the claimant keeps the claim live.
    assert_eq!(
        state(&[
            comment("sam", "NONE", "/claim", OLD),
            comment("Sam", "NONE", "still on it", RECENT)
        ]),
        ClaimState::Live
    );
    // No time and no association: the safe reading is a live claim.
    let unknown = Comment {
        author: "".into(),
        association: "".into(),
        start: "/claim".into(),
        created: None,
    };
    assert_eq!(state(&[unknown]), ClaimState::Live);
    assert_eq!(state(&[]), ClaimState::Free);
    // A text that only holds the word is not a claim line.
    assert_eq!(
        state(&[comment("sam", "NONE", "i think kim claimed: this", RECENT)]),
        ClaimState::Free
    );
    // An author who can set labels claims with the label, not with the comment.
    for setter in ["OWNER", "MEMBER", "COLLABORATOR"] {
        assert_eq!(
            state(&[comment("boss", setter, "claimed: m5-worker-1", RECENT)]),
            ClaimState::Free,
            "{setter}"
        );
    }
}

#[test]
fn an_old_claim_is_not_stale_by_the_comment_alone() {
    assert_eq!(
        state(&[comment("Sam", "NONE", "claimed: sam", OLD)]),
        old(&["sam"])
    );
    // A comment of a different person is not a sign.
    assert_eq!(
        state(&[
            comment("sam", "NONE", "/claim", OLD),
            comment("kim", "NONE", "any news?", RECENT)
        ]),
        old(&["sam"])
    );
    assert_eq!(
        state(&[
            comment("sam", "NONE", "/claim", OLD),
            comment("kim", "NONE", "/claim", OLD)
        ]),
        old(&["kim", "sam"])
    );
}

#[test]
fn an_ended_claim_is_never_live_again() {
    for end in [
        "unclaim",
        "/unclaim",
        "claim withdrawn - no time",
        "releasing this claim",
        "the issue is free",
    ] {
        assert_eq!(
            state(&[
                comment("sam", "NONE", "/claim", RECENT),
                comment("sam", "NONE", end, RECENT)
            ]),
            ClaimState::Free,
            "{end}"
        );
    }
    // Only a new claim line is a claim again.
    assert_eq!(
        state(&[
            comment("sam", "NONE", "/claim", OLD),
            comment("sam", "NONE", "/unclaim", OLD),
            comment("sam", "NONE", "claimed: again", RECENT)
        ]),
        ClaimState::Live
    );
    assert_eq!(
        state(&[
            comment("sam", "NONE", "/claim", OLD),
            comment("sam", "NONE", "/unclaim", OLD),
            comment("sam", "NONE", "thanks", RECENT)
        ]),
        ClaimState::Free
    );
    // A person who can set labels releases the claim. A later comment of the claimant does not start it again.
    for text in [
        "claim by @sam released (stale: no open pr, branch commit or comment",
        "claim by @Sam withdrawn - issue is free again",
    ] {
        let release = comment("boss", "OWNER", text, RECENT);
        assert_eq!(
            state(&[comment("sam", "NONE", "/claim", OLD), release.clone()]),
            ClaimState::Free,
            "{text}"
        );
        assert_eq!(
            state(&[
                comment("sam", "NONE", "/claim", RECENT),
                release.clone(),
                comment("sam", "NONE", "wait", RECENT)
            ]),
            ClaimState::Free
        );
        assert_eq!(
            state(&[comment("kim", "NONE", "/claim", OLD), release]),
            old(&["kim"]),
            "the release names a different person"
        );
    }
    // The same text from a person who cannot set labels releases nothing.
    assert_eq!(
        state(&[
            comment("sam", "NONE", "/claim", OLD),
            comment("kim", "NONE", "claim by @sam released", RECENT)
        ]),
        old(&["sam"])
    );
}

#[test]
fn the_issue_number_is_read_as_a_whole_number() {
    for (text, marked, found) in [
        ("issue/104-fix", false, true),
        ("104", false, true),
        ("fix-1045", false, false),
        ("fix-0104", false, false),
        ("v2-104b", false, true),
        ("Fixes #104.", true, true),
        ("see NeoTech/Camcraft#104", true, true),
        ("https://github.com/a/b/issues/104", true, true),
        ("#1040 and 104 parts", true, false),
        ("", true, false),
    ] {
        assert_eq!(has_number(text, 104, marked), found, "{text}");
    }
}

#[test]
fn an_open_pull_request_of_the_claimant_for_the_issue() {
    let list = json!([
        {"author": {"login": "Sam"}, "headRefName": "issue/104-fix", "title": "fix", "body": null},
        {"author": {"login": "kim"}, "headRefName": "patch-1", "title": "fix", "body": "text\nFixes #105"},
    ]);
    let prs = parse_prs(&list.to_string()).unwrap();
    assert!(prs[0].is_for(104, "sam") && !prs[0].is_for(104, "kim") && !prs[0].is_for(105, "sam"));
    assert!(prs[1].is_for(105, "kim") && !prs[1].is_for(10, "kim"));
    // A number in the branch name is read as the issue (`patch-1` holds issue 1): the safe side.
    assert!(prs[1].is_for(1, "kim"));
    assert_eq!(parse_prs("[]").unwrap(), vec![]);
    for bad in [
        "",
        "{}",
        "[1]",
        "[{\"headRefName\": \"x\"}]",
        "[{\"author\": {\"login\": \"a\"}, \"body\": \"SECRET-BODY\"}]",
    ] {
        let err = parse_prs(bad).unwrap_err();
        assert!(!err.to_string().contains("SECRET-BODY"), "{bad}");
    }
}

#[test]
fn a_branch_commit_in_the_window() {
    let fork = |parent: &str, pushed: &str, refs: serde_json::Value| {
        let count = refs.as_array().unwrap().len();
        json!({"pushedAt": pushed, "parent": {"nameWithOwner": parent}, "refs": {"totalCount": count, "nodes": refs}})
    };
    let answer = |total: u64, nodes: serde_json::Value| {
        json!({"data": {"user": {"repositories": {"totalCount": total, "nodes": nodes}}}})
            .to_string()
    };
    let cutoff = parse_time(OLD).unwrap();
    let text = answer(
        2,
        json!([
            fork(
                "neotech/camcraft",
                RECENT,
                json!([{"name": "issue/104-fix", "target": {"committedDate": RECENT}}, {"name": "issue/105-x", "target": {"committedDate": OLD}}, {"name": "issue/106-x", "target": {}}])
            ),
            fork(
                "other/repo",
                RECENT,
                json!([{"name": "issue/107-x", "target": {"committedDate": RECENT}}])
            ),
        ]),
    );
    let branches = parse_branches(&text, "NeoTech/Camcraft", cutoff).unwrap();
    assert_eq!(branches.len(), 3, "only the fork of this repository");
    assert!(branch_is_live(&branches, 104, cutoff));
    assert!(
        !branch_is_live(&branches, 105, cutoff),
        "a commit at the edge of the window is not in it"
    );
    assert!(
        branch_is_live(&branches, 106, cutoff),
        "a commit with no time counts as new"
    );
    assert!(!branch_is_live(&branches, 107, cutoff) && !branch_is_live(&branches, 10, cutoff));
    // No fork is a full answer with no branch.
    assert_eq!(
        parse_branches(&answer(0, json!([])), "a/b", cutoff).unwrap(),
        vec![]
    );
    // More forks than the page, and no fork of the repository in it. The forks with the newest push come first:
    // a last fork with an old push proves that no later fork has a new commit. A last fork with a new push proves nothing.
    assert_eq!(
        parse_branches(
            &answer(21, json!([fork("x/y", OLD, json!([]))])),
            "a/b",
            cutoff
        )
        .unwrap(),
        vec![]
    );
    assert!(parse_branches(
        &answer(21, json!([fork("x/y", RECENT, json!([]))])),
        "a/b",
        cutoff
    )
    .is_err());
    assert!(parse_branches(
        &answer(
            21,
            json!([{"parent": {"nameWithOwner": "x/y"}, "refs": {"totalCount": 0, "nodes": []}}])
        ),
        "a/b",
        cutoff
    )
    .is_err());
    // A fork with more branches for the number than the page holds proves nothing.
    let cut = json!([{"pushedAt": RECENT, "parent": {"nameWithOwner": "a/b"}, "refs": {"totalCount": 101, "nodes": [{"name": "x-9", "target": {"committedDate": OLD}}]}}]);
    assert!(parse_branches(&answer(1, cut), "a/b", cutoff).is_err());
    for bad in [
        "",
        "{}",
        "{\"data\": {\"user\": null}}",
        "{\"data\": {\"user\": {\"repositories\": {\"nodes\": []}}}}",
    ] {
        assert!(parse_branches(bad, "a/b", cutoff).is_err(), "{bad}");
    }
}
