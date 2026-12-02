//! The claim comment of a contributor and the three signs that keep it live (a comment, an open pull request, a branch commit, each in the live window); rule of NeoTech/Camcraft AGENTS.md "A claim must be live". Reads the JSON of `gh pr list --json author,headRefName,title,body` (GitHub CLI manual) and of the GitHub GraphQL API (`User.repositories`, `Repository.refs`, GitHub GraphQL API docs).

use std::collections::BTreeMap;

use serde_json::Value;

use crate::error::CoorError;
use crate::pick_issue::{parse_time, Comment};
use crate::pick_rules::ClaimRules;

/// What the comments of one issue say about a contributor claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimState {
    /// No claim, or each claim has ended.
    Free,
    /// A claimant commented in the live window (or a comment has no time).
    Live,
    /// A claim has not ended, but the last comment of each claimant is too
    /// old. The pull requests and the branches of these claimants decide.
    Old(Vec<String>),
}

/// The second and third sign of an old claim, as GitHub shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    /// A claimant has an open pull request for the issue. The claim is live
    /// and holds no lane slot ("from the claim until its PR is open").
    OpenPr,
    /// The branch of a claimant for the issue has a commit in the live window.
    Branch,
    /// The read was complete and found no sign: the claim is stale.
    Stale,
}

/// The signs of the old claims, by issue number. An issue that is not in
/// the map was not read: its claim is held as live (the safe side).
pub type Signs = BTreeMap<u64, Sign>;

/// One claim that has not ended: a contributor who cannot set labels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenClaim {
    /// The login in lower case.
    pub login: String,
    /// The time of the claim line that started the claim. `None` if the list gave no time.
    pub claimed: Option<i64>,
    /// The time of the last comment of the claimant (each comment counts). `None` if a comment has no time.
    pub last: Option<i64>,
}

/// The claims of one issue that have not ended, the earliest claim first.
/// A comment of a label setter is never a claim: that person can set the
/// `claimed` label, and the label is the record. The comments are in time order.
pub fn open_claims(rules: &ClaimRules, comments: &[Comment]) -> Vec<OpenClaim> {
    let starts = |comment: &Comment, list: &[String]| {
        list.iter()
            .any(|prefix| comment.start.starts_with(&prefix.to_lowercase()))
    };
    // author (lower case) -> (the start of an open claim, the time of the last comment)
    let mut authors: BTreeMap<String, (Option<Option<i64>>, Option<i64>)> = BTreeMap::new();
    for comment in comments {
        if rules
            .label_setters
            .iter()
            .any(|known| known.eq_ignore_ascii_case(&comment.association))
        {
            // A person who can set labels can release the claim of a contributor.
            for prefix in &rules.release_prefixes {
                let login = comment
                    .start
                    .strip_prefix(&prefix.to_lowercase())
                    .and_then(|rest| rest.split_whitespace().next());
                if let Some(state) = login.and_then(|login| authors.get_mut(login)) {
                    state.0 = None;
                }
            }
            continue;
        }
        let state = authors
            .entry(comment.author.to_lowercase())
            .or_insert((None, Some(i64::MIN)));
        if starts(comment, &rules.end_prefixes) {
            state.0 = None;
        } else if starts(comment, &rules.prefixes) && state.0.is_none() {
            state.0 = Some(comment.created);
        }
        state.1 = match (state.1, comment.created) {
            (Some(last), Some(at)) => Some(last.max(at)),
            _ => None,
        };
    }
    let mut claims: Vec<OpenClaim> = authors
        .into_iter()
        .filter_map(|(login, (claimed, last))| {
            claimed.map(|claimed| OpenClaim {
                login,
                claimed,
                last,
            })
        })
        .collect();
    claims.sort_by_key(|claim| claim.claimed.unwrap_or(i64::MIN));
    claims
}

/// Read the claim comments of one issue. The comments are in time order.
pub fn claim_state(rules: &ClaimRules, comments: &[Comment], now: i64) -> ClaimState {
    let edge = cutoff(rules, now);
    let mut claims = open_claims(rules, comments);
    if claims
        .iter()
        .any(|claim| claim.last.is_none_or(|at| at > edge))
    {
        ClaimState::Live
    } else if claims.is_empty() {
        ClaimState::Free
    } else {
        claims.sort_by(|a, b| a.login.cmp(&b.login));
        ClaimState::Old(claims.into_iter().map(|claim| claim.login).collect())
    }
}

/// The start of the live window: a sign must be newer than this time.
pub fn cutoff(rules: &ClaimRules, now: i64) -> i64 {
    now.saturating_sub(i64::from(rules.live_hours) * 3600)
}

/// True if `text` holds the issue number as a whole number. With `marked`,
/// the number must come after `#` or `issues/` (a reference in prose).
pub fn has_number(text: &str, issue: u64, marked: bool) -> bool {
    let wanted = issue.to_string();
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if !bytes[at].is_ascii_digit() {
            at += 1;
            continue;
        }
        let start = at;
        while at < bytes.len() && bytes[at].is_ascii_digit() {
            at += 1;
        }
        let before = &bytes[..start];
        let mark_ok = !marked || before.ends_with(b"#") || before.ends_with(b"issues/");
        if mark_ok && bytes[start..at] == *wanted.as_bytes() {
            return true;
        }
    }
    false
}

/// One open pull request. The text is kept only for the issue reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPr {
    /// The pull request number, if the list has the field `number`.
    pub number: Option<u64>,
    pub author: String,
    pub head: String,
    /// The title and the body.
    pub text: String,
}

impl OpenPr {
    /// True if this is a pull request of `claimant` for the issue: the head
    /// branch has the issue number, or the title or body refers to it.
    pub fn is_for(&self, issue: u64, claimant: &str) -> bool {
        self.author.eq_ignore_ascii_case(claimant)
            && (has_number(&self.head, issue, false) || has_number(&self.text, issue, true))
    }
}

fn bad(what: &str) -> CoorError {
    CoorError::Protocol(format!("the {what} from GitHub is not valid"))
}

/// Read the list of `gh pr list --json author,headRefName,title,body`. The
/// error text has no pull request text.
pub fn parse_prs(text: &str) -> Result<Vec<OpenPr>, CoorError> {
    let value: Value = serde_json::from_str(text).map_err(|_| bad("pull request list"))?;
    let items = value.as_array().ok_or_else(|| bad("pull request list"))?;
    items
        .iter()
        .map(|item| {
            let field = |name: &str| item.get(name).and_then(Value::as_str).unwrap_or("");
            let author = item
                .get("author")
                .and_then(|who| who.get("login"))
                .and_then(Value::as_str);
            let head = item.get("headRefName").and_then(Value::as_str);
            match (item.is_object(), author, head) {
                (true, Some(author), Some(head)) => Ok(OpenPr {
                    number: item.get("number").and_then(Value::as_u64),
                    author: author.into(),
                    head: head.into(),
                    text: format!("{}\n{}", field("title"), field("body")),
                }),
                _ => Err(bad("pull request list")),
            }
        })
        .collect()
}

/// One branch of a fork: its name and the time of its last commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    /// Seconds from 1970-01-01 UTC. `None` if GitHub gave no time.
    pub committed: Option<i64>,
}

/// The GraphQL query for the forks of one user, the forks with the newest
/// push first, each with its branches whose name holds the text `$number`.
pub const BRANCH_QUERY: &str = "query($login:String!,$number:String!){user(login:$login){repositories(first:20,isFork:true,ownerAffiliations:OWNER,orderBy:{field:PUSHED_AT,direction:DESC}){totalCount nodes{pushedAt parent{nameWithOwner} refs(refPrefix:\"refs/heads/\",query:$number,first:100){totalCount nodes{name target{... on Commit{committedDate}}}}}}}}";

/// Read the answer of `BRANCH_QUERY`: the branches of each fork of `repo`
/// that the user owns. An answer that can be cut is an error, because it
/// proves nothing: a fork with more branches than its page holds, or a page
/// with no fork of `repo` whose last fork has a push newer than `cutoff`.
/// (A fork after a last fork with an older push has no commit in the window.)
pub fn parse_branches(text: &str, repo: &str, cutoff: i64) -> Result<Vec<Branch>, CoorError> {
    let value: Value = serde_json::from_str(text).map_err(|_| bad("branch list"))?;
    let repositories = value
        .pointer("/data/user/repositories")
        .filter(|v| v.is_object())
        .ok_or_else(|| bad("branch list"))?;
    let nodes = repositories
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("branch list"))?;
    let total = repositories
        .get("totalCount")
        .and_then(Value::as_u64)
        .ok_or_else(|| bad("branch list"))?;
    let mut branches = Vec::new();
    let mut forks = 0;
    for node in nodes {
        let parent = node
            .pointer("/parent/nameWithOwner")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !parent.eq_ignore_ascii_case(repo) {
            continue;
        }
        forks += 1;
        let refs = node
            .get("refs")
            .filter(|v| v.is_object())
            .ok_or_else(|| bad("branch list"))?;
        let list = refs
            .get("nodes")
            .and_then(Value::as_array)
            .ok_or_else(|| bad("branch list"))?;
        if refs
            .get("totalCount")
            .and_then(Value::as_u64)
            .is_none_or(|count| count > list.len() as u64)
        {
            return Err(bad("branch list (it is cut)"));
        }
        for branch in list {
            let name = branch
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| bad("branch list"))?;
            let committed = branch
                .pointer("/target/committedDate")
                .and_then(Value::as_str)
                .and_then(parse_time);
            branches.push(Branch {
                name: name.into(),
                committed,
            });
        }
    }
    let last_push = nodes
        .last()
        .and_then(|node| node.get("pushedAt"))
        .and_then(Value::as_str)
        .and_then(parse_time);
    if forks == 0 && total > nodes.len() as u64 && last_push.is_none_or(|at| at > cutoff) {
        return Err(bad("branch list (it is cut)"));
    }
    Ok(branches)
}

/// True if a branch for the issue has a commit newer than `cutoff`. A
/// branch for the issue has the issue number in its name (`issue/N-<slug>`).
/// A commit with no time counts as new.
pub fn branch_is_live(branches: &[Branch], issue: u64, cutoff: i64) -> bool {
    branches.iter().any(|branch| {
        has_number(&branch.name, issue, false) && branch.committed.is_none_or(|at| at > cutoff)
    })
}

#[cfg(test)]
#[path = "claim_tests.rs"]
mod tests;
