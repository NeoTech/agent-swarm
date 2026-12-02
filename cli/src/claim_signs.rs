//! Reads the second and third sign of an old contributor claim from GitHub: an open pull request of the claimant for the issue, and a commit in the live window on the claimant's branch for it (NeoTech/Camcraft AGENTS.md "A claim must be live"). The GitHub CLI is the child process (`gh pr list`, `gh api graphql`, GitHub CLI manual); it holds the GitHub login.

use std::collections::BTreeMap;

use crate::claim::{self, ClaimState, Sign, Signs, BRANCH_QUERY};
use crate::error::CoorError;
use crate::issue_source::GH_LIMIT;
use crate::pick_issue::Issue;
use crate::pick_rules::PickRules;

/// The most branch reads of one run (one for each claimant of each old
/// claim with no pull request). The claims after these are held as live.
pub const MAX_BRANCH_READS: u32 = 20;

/// The issues with an old claim that the signs decide, each with its
/// claimants. An issue with a skip label is not in the list: its label is
/// the record, and it is not a candidate.
pub fn old_claims(rules: &PickRules, issues: &[Issue], now: i64) -> Vec<(u64, Vec<String>)> {
    let mut old = Vec::new();
    for issue in issues {
        if rules
            .skip_labels
            .iter()
            .any(|label| issue.labels.contains(label))
        {
            continue;
        }
        if let ClaimState::Old(claimants) = claim::claim_state(&rules.claims, &issue.comments, now)
        {
            old.push((issue.number, claimants));
        }
    }
    old.sort();
    old
}

/// The arguments of the GitHub CLI for the open pull requests.
pub fn pr_args(repo: &str) -> Vec<String> {
    let limit = GH_LIMIT.to_string();
    [
        "pr",
        "list",
        "--repo",
        repo,
        "--state",
        "open",
        "--limit",
        limit.as_str(),
        "--json",
        "author,headRefName,title,body",
    ]
    .iter()
    .map(|word| word.to_string())
    .collect()
}

/// The arguments of the GitHub CLI for the branches of the forks of a user
/// whose name holds the issue number. `-f` sends the text as it is: it
/// reads no file and no environment.
pub fn branch_args(login: &str, issue: u64) -> Vec<String> {
    let field = |text: String| ["-f".to_string(), text];
    let mut args = vec!["api".to_string(), "graphql".to_string()];
    args.extend(field(format!("query={BRANCH_QUERY}")));
    args.extend(field(format!("login={login}")));
    args.extend(field(format!("number={issue}")));
    args
}

/// True for a GitHub user name: `a-z 0-9 -`, 1 to 39 characters.
pub fn is_login(login: &str) -> bool {
    (1..=39).contains(&login.len())
        && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !login.starts_with('-')
}

/// The claimant whose own sign keeps an old claim live, for each issue with
/// the sign `OpenPr` or `Branch`: the earliest such claimant.
pub type Live = BTreeMap<u64, String>;

/// Read the signs of the old claims. `run` starts the GitHub CLI with the
/// given arguments and gives its stdout. A read that fails gives no sign for
/// its issues (they are held as live) and one note.
pub fn gather(
    old: &[(u64, Vec<String>)],
    repo: &str,
    cutoff: i64,
    run: &dyn Fn(Vec<String>) -> Result<String, CoorError>,
    notes: &mut Vec<String>,
) -> Signs {
    gather_live(old, repo, cutoff, run, notes).0
}

/// As `gather`, and also the claimant that each live sign belongs to.
pub fn gather_live(
    old: &[(u64, Vec<String>)],
    repo: &str,
    cutoff: i64,
    run: &dyn Fn(Vec<String>) -> Result<String, CoorError>,
    notes: &mut Vec<String>,
) -> (Signs, Live) {
    let (mut signs, mut owners) = (Signs::new(), Live::new());
    if old.is_empty() {
        return (signs, owners);
    }
    let prs = match run(pr_args(repo)).and_then(|text| claim::parse_prs(&text)) {
        Ok(prs) => prs,
        Err(err) => {
            notes.push(format!("cannot read the open pull requests, so {} issue(s) with an old claim comment are held: {err}", old.len()));
            return (signs, owners);
        }
    };
    let cut = prs.len() >= GH_LIMIT;
    let (mut reads, mut not_read) = (0u32, 0u32);
    for (issue, claimants) in old {
        if let Some(claimant) = claimants
            .iter()
            .find(|claimant| prs.iter().any(|pr| pr.is_for(*issue, claimant)))
        {
            signs.insert(*issue, Sign::OpenPr);
            owners.insert(*issue, claimant.clone());
            continue;
        }
        // A cut pull request list cannot prove "no open PR".
        let mut complete = !cut;
        // The first claimant (in claim order) whose own branch is live.
        let mut live = None;
        for claimant in claimants {
            if !is_login(claimant) || reads >= MAX_BRANCH_READS {
                complete = false;
                continue;
            }
            reads += 1;
            match run(branch_args(claimant, *issue))
                .and_then(|text| claim::parse_branches(&text, repo, cutoff))
            {
                Ok(list) if claim::branch_is_live(&list, *issue, cutoff) => {
                    live = Some(claimant);
                    break;
                }
                Ok(_) => {}
                Err(_) => complete = false,
            }
        }
        if let Some(claimant) = live {
            signs.insert(*issue, Sign::Branch);
            // `complete` is still true only if each earlier claimant was proved to have no
            // open pull request and no live branch. Else no owner: the earliest claimant
            // keeps the claim on the safe side (#214).
            if complete {
                owners.insert(*issue, claimant.clone());
            }
        } else if complete {
            signs.insert(*issue, Sign::Stale);
        } else {
            not_read += 1;
        }
    }
    if not_read > 0 {
        notes.push(format!("cannot read the pull requests or the branches of each claimant, so {not_read} issue(s) with an old claim comment are held"));
    }
    (signs, owners)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    fn branch_answer(parent: &str, name: &str, at: &str) -> String {
        json!({"data": {"user": {"repositories": {"totalCount": 1, "nodes": [
            {"pushedAt": at, "parent": {"nameWithOwner": parent}, "refs": {"totalCount": 1, "nodes": [{"name": name, "target": {"committedDate": at}}]}},
        ]}}}})
        .to_string()
    }

    #[test]
    fn the_three_results_and_the_calls_that_give_them() {
        let old = vec![
            (104, vec!["sam".to_string()]),
            (105, vec!["kim".to_string()]),
            (106, vec!["lee".to_string()]),
            (107, vec!["bad login".to_string()]),
        ];
        let calls = RefCell::new(Vec::new());
        let run = |args: Vec<String>| -> Result<String, CoorError> {
            calls.borrow_mut().push(args.clone());
            if args[0] == "pr" {
                return Ok(json!([{"author": {"login": "Sam"}, "headRefName": "issue/104-fix", "title": "t", "body": "b"}]).to_string());
            }
            match args.get(5).map(String::as_str) {
                Some("login=kim") => {
                    Ok(branch_answer("a/b", "issue/105-x", "2026-11-29T00:00:00Z"))
                }
                Some("login=lee") => {
                    Ok(branch_answer("a/b", "issue/106-x", "2026-11-01T00:00:00Z"))
                }
                _ => Err(CoorError::Transport("down".into())),
            }
        };
        let mut notes = Vec::new();
        let cutoff = crate::pick_issue::parse_time("2026-11-27T12:00:00Z").unwrap();
        let signs = gather(&old, "a/b", cutoff, &run, &mut notes);
        assert_eq!(
            signs,
            Signs::from([(104, Sign::OpenPr), (105, Sign::Branch), (106, Sign::Stale)])
        );
        assert_eq!(
            notes.len(),
            1,
            "107 has a claimant that is not a login: it is held"
        );
        // One pull request call, and one branch call for each claimant with no pull request.
        let calls = calls.borrow();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0][..4], ["pr", "list", "--repo", "a/b"]);
        assert_eq!(
            (calls[1][..3].to_vec(), calls[1][5].as_str()),
            (
                vec!["api".to_string(), "graphql".to_string(), "-f".to_string()],
                "login=kim"
            )
        );
        assert_eq!(calls[1][7], "number=105");
        assert!(!calls
            .iter()
            .flatten()
            .any(|word| word.to_lowercase().contains("token")));
    }

    #[test]
    fn no_old_claim_makes_no_call_and_a_failed_read_gives_no_sign() {
        let never = |_: Vec<String>| -> Result<String, CoorError> {
            Err(CoorError::Io("must not run".into()))
        };
        let mut notes = Vec::new();
        assert!(gather(&[], "a/b", 0, &never, &mut notes).is_empty() && notes.is_empty());
        let old = vec![(104, vec!["sam".to_string()])];
        assert!(gather(&old, "a/b", 0, &never, &mut notes).is_empty());
        assert_eq!(notes.len(), 1);
        // The pull requests are read, the branches are not: no sign.
        let half = |args: Vec<String>| {
            if args[0] == "pr" {
                Ok("[]".to_string())
            } else {
                Err(CoorError::Transport("down".into()))
            }
        };
        notes.clear();
        assert!(gather(&old, "a/b", 0, &half, &mut notes).is_empty());
        assert_eq!(notes.len(), 1);
        // A fork of a different repository gives no branch: the claim is stale.
        let other = |args: Vec<String>| {
            if args[0] == "pr" {
                Ok("[]".to_string())
            } else {
                Ok(branch_answer("x/y", "issue/104-x", "2999-01-01T00:00:00Z"))
            }
        };
        assert_eq!(
            gather(&old, "a/b", 0, &other, &mut Vec::new()),
            Signs::from([(104, Sign::Stale)])
        );
    }

    #[test]
    fn the_live_sign_names_the_claimant_whose_own_branch_or_pull_request_is_live() {
        // alice claimed first; her branch is stale. bob claimed later; his branch is live.
        let old = vec![
            (7, vec!["alice".to_string(), "bob".to_string()]),
            (8, vec!["kim".to_string(), "lee".to_string()]),
        ];
        let run = |args: Vec<String>| -> Result<String, CoorError> {
            if args[0] == "pr" {
                return Ok(json!([{"author": {"login": "lee"}, "headRefName": "lee/8", "title": "t", "body": "Fixes #8"}]).to_string());
            }
            match args.get(5).map(String::as_str) {
                Some("login=alice") => {
                    Ok(branch_answer("a/b", "issue/7-a", "2026-11-20T00:00:00Z"))
                }
                Some("login=bob") => Ok(branch_answer("a/b", "issue/7-b", "2026-11-29T00:00:00Z")),
                _ => Err(CoorError::Transport("down".into())),
            }
        };
        let cutoff = crate::pick_issue::parse_time("2026-11-27T12:00:00Z").unwrap();
        let (signs, live) = gather_live(&old, "a/b", cutoff, &run, &mut Vec::new());
        assert_eq!(signs, Signs::from([(7, Sign::Branch), (8, Sign::OpenPr)]));
        assert_eq!(
            live,
            Live::from([(7, "bob".to_string()), (8, "lee".to_string())])
        );
    }

    #[test]
    fn a_later_live_branch_names_no_owner_when_an_earlier_claimant_is_not_proved_stale() {
        // 7: alice's branch read fails. 8: the first claimant is not a login. bob and lee have a live branch.
        let old = vec![
            (7, vec!["alice".to_string(), "bob".to_string()]),
            (8, vec!["bad login".to_string(), "lee".to_string()]),
        ];
        let live_branches = |args: Vec<String>, prs: &str| -> Result<String, CoorError> {
            if args[0] == "pr" {
                return Ok(prs.to_string());
            }
            match args.get(5).map(String::as_str) {
                Some("login=bob") => Ok(branch_answer("a/b", "issue/7-b", "2026-11-29T00:00:00Z")),
                Some("login=lee") => Ok(branch_answer("a/b", "issue/8-l", "2026-11-29T00:00:00Z")),
                Some("login=ann") => Ok(branch_answer("a/b", "issue/9-a", "2026-11-01T00:00:00Z")),
                Some("login=cal") => Ok(branch_answer("a/b", "issue/9-c", "2026-11-29T00:00:00Z")),
                _ => Err(CoorError::Transport("down".into())),
            }
        };
        let cutoff = crate::pick_issue::parse_time("2026-11-27T12:00:00Z").unwrap();
        let run = |args: Vec<String>| live_branches(args, "[]");
        let (signs, live) = gather_live(&old, "a/b", cutoff, &run, &mut Vec::new());
        assert_eq!(signs, Signs::from([(7, Sign::Branch), (8, Sign::Branch)]));
        assert!(live.is_empty(), "the earliest claimant keeps it: {live:?}");

        // A cut pull request list: ann's branch is old, but she can have an open
        // pull request past the cut. cal's branch is live: still no owner.
        let old = vec![(9, vec!["ann".to_string(), "cal".to_string()])];
        let full = serde_json::Value::Array(vec![
            json!({"author": {"login": "x"}, "headRefName": "x/1", "title": "t", "body": "b"});
            GH_LIMIT
        ])
        .to_string();
        let run = |args: Vec<String>| live_branches(args, &full);
        let (signs, live) = gather_live(&old, "a/b", cutoff, &run, &mut Vec::new());
        assert_eq!(signs, Signs::from([(9, Sign::Branch)]));
        assert!(live.is_empty(), "{live:?}");
    }

    #[test]
    fn logins_and_arguments() {
        for good in ["sam", "a-b-9", "A1"] {
            assert!(is_login(good), "{good}");
        }
        for bad in ["", "-sam", "sam kim", "sam[bot]", "@file", &"a".repeat(40)] {
            assert!(!is_login(bad), "{bad}");
        }
        assert_eq!(
            branch_args("sam", 104)[4..],
            ["-f", "login=sam", "-f", "number=104"]
        );
        assert!(pr_args("a/b").contains(&"author,headRefName,title,body".to_string()));
    }
}
