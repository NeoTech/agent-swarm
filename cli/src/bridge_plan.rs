//! The plan of `coor bridge github` (NeoTech/agent-swarm#202): which `github:<login>` leases the bridge holds, from the live claim comments of outside contributors (rule of NeoTech/Camcraft AGENTS.md "A claim must be live") and their open pull requests (GitHub CLI manual, `gh pr list --json`), and which leases it ends. Pure functions: the caller reads GitHub and the broker.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::bridge_rules::{is_bridge_login, is_lease_branch};
use crate::claim::{self, OpenPr, Sign, Signs};
use crate::claim_signs::Live;
use crate::error::CoorError;
use crate::pick_issue::Issue;
use crate::pick_rules::ClaimRules;

/// The agent name prefix of a GitHub-only contributor (docs/protocol.md, section 24).
pub const HOLDER_PREFIX: &str = "github:";

/// Why the bridge holds an issue for a contributor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The claimant commented on the issue in the live window.
    Comment,
    /// The claimant has an open pull request for the issue.
    OpenPr,
    /// The branch of the claimant for the issue has a commit in the live window.
    Branch,
    /// GitHub did not answer for the signs: the claim is held as live (the safe side).
    NotRead,
}

impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Why::Comment => "a comment in the last 48 h",
            Why::OpenPr => "an open pull request",
            Why::Branch => "a branch commit in the last 48 h",
            Why::NotRead => "the signs were not read, held as live",
        }
    }
}

/// One lease that the bridge must hold: the issue, the claimant and the link of its pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hold {
    pub issue: u64,
    /// The login in lower case.
    pub login: String,
    pub pr: Option<u64>,
    pub branch: Option<String>,
    pub why: Why,
}

impl Hold {
    pub fn holder(&self) -> String {
        format!("{HOLDER_PREFIX}{}", self.login)
    }
}

/// One live lease of the broker whose holder is a `github:` agent, with its stored link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub issue: u64,
    pub holder: String,
    pub pr: Option<u64>,
    pub branch: Option<String>,
}

/// For a cut pull request list: a hold with no pull request in the list keeps
/// the link that its lease has now. The list cannot prove that the pull
/// request is gone, and the take sends the full link (null clears it).
pub fn keep_links(holds: &mut [Hold], held: &[Held]) {
    for hold in holds.iter_mut().filter(|hold| hold.pr.is_none()) {
        if let Some(lease) = held
            .iter()
            .find(|lease| lease.issue == hold.issue && lease.holder == hold.holder())
        {
            hold.pr = lease.pr;
            hold.branch = lease.branch.clone();
        }
    }
}

/// One step of a bridge pass. The releases come first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Release {
        issue: u64,
        holder: String,
        reason: String,
    },
    Take(Hold),
}

/// The open pull request of `login` for the issue with the lowest number, if any.
fn pr_of<'a>(prs: &'a [OpenPr], issue: u64, login: &str) -> Option<&'a OpenPr> {
    prs.iter()
        .filter(|pr| pr.is_for(issue, login))
        .min_by_key(|pr| pr.number.unwrap_or(u64::MAX))
}

fn hold(issue: u64, login: &str, prs: &[OpenPr], why: Why) -> Hold {
    let pr = pr_of(prs, issue, login);
    Hold {
        issue,
        login: login.to_string(),
        pr: pr.and_then(|pr| pr.number),
        // A head branch that the broker refuses (git allows `fix+4`) is not linked: the lease still holds.
        branch: pr
            .map(|pr| pr.head.clone())
            .filter(|head| is_lease_branch(head)),
        why,
    }
}

/// What the comments and the pull requests say about one issue.
enum Decision {
    Hold(Hold),
    /// Each open claim is older than the live window and has no pull request: the branches decide.
    Old(Vec<String>),
    Free,
}

fn decide(
    rules: &ClaimRules,
    issue: &Issue,
    prs: &[OpenPr],
    skip: &[String],
    now: i64,
) -> Decision {
    let edge = claim::cutoff(rules, now);
    // Only a person who cannot set labels is mirrored. A login with a coor agent is skipped.
    // A login that the broker refuses is not mirrored: `unmirrored` gives the note.
    let claims: Vec<_> = claim::open_claims(rules, &issue.comments)
        .into_iter()
        .filter(|claim| is_bridge_login(&claim.login) && !skip.contains(&claim.login))
        .collect();
    // The earliest live claim holds the issue: a later claimant cannot take it.
    for claim in &claims {
        if claim.last.is_none_or(|at| at > edge) {
            return Decision::Hold(hold(issue.number, &claim.login, prs, Why::Comment));
        }
        if pr_of(prs, issue.number, &claim.login).is_some() {
            return Decision::Hold(hold(issue.number, &claim.login, prs, Why::OpenPr));
        }
    }
    if claims.is_empty() {
        Decision::Free
    } else {
        Decision::Old(claims.into_iter().map(|claim| claim.login).collect())
    }
}

/// Reads the branch sign of each old claim: `(issue, claimants)` in, the
/// signs and the claimant of each live sign out.
pub type SignReader<'a> = dyn FnMut(&[(u64, Vec<String>)]) -> (Signs, Live) + 'a;

/// The leases that the bridge must hold. `signs` reads the branch sign of
/// the old claims (worker: `claim_signs::gather_live`). A live sign holds the
/// issue for the claimant it belongs to, not for the earliest claimant. An
/// old claim that it did not read is held as live for the earliest claimant,
/// as `coor next` does.
pub fn holds(
    rules: &ClaimRules,
    issues: &[Issue],
    prs: &[OpenPr],
    skip: &[String],
    now: i64,
    signs: &mut SignReader<'_>,
) -> Vec<Hold> {
    let mut found = Vec::new();
    let mut old = Vec::new();
    for issue in issues {
        match decide(rules, issue, prs, skip, now) {
            Decision::Hold(hold) => found.push(hold),
            Decision::Old(claimants) => old.push((issue.number, claimants)),
            Decision::Free => {}
        }
    }
    if !old.is_empty() {
        let (read, live) = signs(&old);
        for (issue, claimants) in &old {
            let first = claimants.first().map(String::as_str).unwrap_or_default();
            // The claimant whose own sign is live; a reader that names none falls back to the earliest.
            let owner = live
                .get(issue)
                .filter(|login| claimants.contains(login))
                .map_or(first, String::as_str);
            match read.get(issue) {
                Some(Sign::Stale) => {}
                Some(Sign::Branch) => found.push(hold(*issue, owner, prs, Why::Branch)),
                Some(Sign::OpenPr) => found.push(hold(*issue, owner, prs, Why::OpenPr)),
                None => found.push(hold(*issue, first, prs, Why::NotRead)),
            }
        }
    }
    found.sort_by_key(|hold| hold.issue);
    found
}

/// The notes of a plan: each value from GitHub that the broker would refuse
/// and that the plan left out. The claim or the lease stays; only the value goes.
pub fn value_notes(rules: &ClaimRules, issues: &[Issue], holds: &[Hold]) -> Vec<String> {
    let mut notes = Vec::new();
    for issue in issues {
        let bad = claim::open_claims(rules, &issue.comments)
            .iter()
            .filter(|claim| !is_bridge_login(&claim.login))
            .count();
        if bad > 0 {
            notes.push(format!(
                "issue:{}: {bad} claim(s) by a login that the broker does not take are not mirrored",
                issue.number
            ));
        }
    }
    for hold in holds {
        if let (Some(pr), None) = (hold.pr, &hold.branch) {
            notes.push(format!(
                "issue:{}: the head branch of pull request {pr} is not a branch name that the broker takes: the bridge asks for the lease without the branch",
                hold.issue
            ));
        }
    }
    notes
}

/// The steps from the leases the broker has to the leases the bridge must hold.
/// `open` is the set of open issues; `complete` is false when the issue list
/// can be cut: then a lease of an issue that is not in the list stays.
pub fn actions(holds: &[Hold], held: &[Held], open: &BTreeSet<u64>, complete: bool) -> Vec<Action> {
    let wanted: BTreeMap<u64, &Hold> = holds.iter().map(|hold| (hold.issue, hold)).collect();
    let mut steps = Vec::new();
    for lease in held {
        let reason = match wanted.get(&lease.issue) {
            Some(hold) if hold.holder() == lease.holder => continue,
            Some(_) => "an earlier live claim of a different contributor holds the issue",
            None if !open.contains(&lease.issue) && !complete => continue,
            None if !open.contains(&lease.issue) => "the issue is closed",
            None => "the claim ended: withdrawn, released or stale",
        };
        steps.push(Action::Release {
            issue: lease.issue,
            holder: lease.holder.clone(),
            reason: reason.to_string(),
        });
    }
    steps.extend(holds.iter().cloned().map(Action::Take));
    steps
}

/// Read the `github:` leases from the answer of `GET .../leases`.
pub fn parse_held(list: &Value) -> Result<Vec<Held>, CoorError> {
    let leases = list["leases"]
        .as_array()
        .ok_or_else(|| CoorError::Protocol("the lease list has no 'leases' list".into()))?;
    Ok(leases
        .iter()
        .filter_map(|lease| {
            let holder = lease["holder"].as_str()?;
            let issue = lease["key"]
                .as_str()?
                .strip_prefix("issue:")?
                .parse()
                .ok()?;
            holder.starts_with(HOLDER_PREFIX).then(|| Held {
                issue,
                holder: holder.to_string(),
                pr: lease["pr"].as_u64(),
                branch: lease["branch"]
                    .as_str()
                    .filter(|branch| is_lease_branch(branch))
                    .map(str::to_string),
            })
        })
        .collect())
}

/// The body of one bridge request (docs/protocol.md, section 24). A take
/// always sends the full link: a null `pr` or `branch` clears the old one,
/// so a closed pull request leaves the lease. An absent field is also null
/// to the broker, so a link to keep is sent again (`keep_links`).
pub fn request(action: &Action) -> Value {
    match action {
        Action::Release {
            issue,
            holder,
            reason,
        } => {
            json!({"op": "release", "key": format!("issue:{issue}"), "holder": holder, "reason": reason})
        }
        Action::Take(hold) => {
            json!({"op": "take", "key": format!("issue:{}", hold.issue), "holder": hold.holder(), "pr": hold.pr, "branch": hold.branch})
        }
    }
}

/// The line of a take that the broker accepted: the pull request link that
/// the broker kept, not the one that the bridge asked for. The broker leaves
/// out a link that a lease of a different agent has (docs/protocol.md, section 24).
pub fn describe_taken(hold: &Hold, answer: &Value) -> String {
    let kept = answer["pr"].as_u64();
    let line = describe(&Action::Take(Hold {
        pr: kept,
        ..hold.clone()
    }));
    match hold.pr {
        Some(asked) if kept != Some(asked) => format!(
            "{line} (the broker did not keep the link to pull request {asked}: a lease of a different agent has it)"
        ),
        _ => line,
    }
}

/// One line for a step, for the output of a pass.
pub fn describe(action: &Action) -> String {
    match action {
        Action::Release {
            issue,
            holder,
            reason,
        } => format!("release issue:{issue} of {holder}: {reason}"),
        Action::Take(hold) => {
            let link = match (hold.pr, &hold.branch) {
                (Some(pr), Some(branch)) => format!(", pull request {pr} ({branch})"),
                (Some(pr), None) => format!(", pull request {pr}"),
                _ => String::new(),
            };
            format!(
                "hold issue:{} for {}: {}{link}",
                hold.issue,
                hold.holder(),
                hold.why.text()
            )
        }
    }
}
