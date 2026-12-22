//! The decision part of `coor digest --riders` (NeoTech/agent-swarm#535): merge loop conditions 1 to 5, the "do not ride" list and the stacked rule of NeoTech/Camcraft docs/process/merge.md ("Merge loop conditions", "Train riders") for one PR on its exact head; each fact that was not read is a failed condition.

use std::collections::HashSet;

use crate::digest_eval::{
    agent_id, evaluate, is_sha, open_change_request, reviewer_marker, same_login, Entry, Note, Pr,
    Reason, Word,
};
use crate::digest_review::merge_holding_findings;
use crate::digest_riders_labels::{labels, merge_line_after};
use crate::digest_riders_outside::{drop_unconfirmed, reviewer_accounts, waits_text};
use crate::digest_riders_text::{
    audit_not_passed, has_gate_record, marker_head, run_green, run_red, GateRun,
};
use crate::digest_rules::{DigestRules, RiderRules};
use crate::error::one_line;

/// One `labeled` or `unlabeled` event of a PR, in time order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelEvent {
    pub label: String,
    pub added: bool,
    pub actor: String,
    pub at: i64,
}

/// Who edited the records of a PR (GitHub GraphQL `editor`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edits {
    /// True when an account other than its author edited the PR body.
    pub body_by_other: bool,
    /// The links of the comments and reviews that GitHub listed.
    pub known: HashSet<String>,
    /// The links of those that an account other than their author edited.
    pub by_other: HashSet<String>,
}

impl Edits {
    /// True when a record counts: GitHub listed it, and no different
    /// account edited it.
    pub fn clean(&self, url: &str) -> bool {
        self.known.contains(url) && !self.by_other.contains(url)
    }
}

/// What was read at GitHub for one PR. `None` and `false` mean: not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub pr: Pr,
    /// `OPEN`, `CLOSED` or `MERGED`.
    pub state: String,
    pub base: String,
    pub reasons: Vec<Reason>,
    /// False when the file list is not complete.
    pub files_read: bool,
    pub notes: Option<Vec<Note>>,
    pub edits: Option<Edits>,
    pub events: Option<Vec<LabelEvent>>,
    /// The workflow runs that the records of the PR name.
    pub runs: Vec<GateRun>,
    /// True when a workflow run that the records name was not read.
    pub runs_unread: bool,
    /// True when the P1 reason comes only from a linked issue that was not
    /// read: it asks for two reviews, but it does not replace the audit.
    pub p1_unread: bool,
    /// Each parent of a stacked PR with its state (`None`: not read).
    pub parents: Vec<(u64, Option<String>)>,
    /// True when the PR body says "stacked" and names no parent there.
    pub stacked_unread: bool,
    /// The open red-main issue that this PR links or that names this PR.
    pub red_main: Option<u64>,
}

/// One failed condition: `1` to `5`, or `ride` for the train rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fail {
    pub condition: &'static str,
    pub reason: String,
}

fn fail(out: &mut Vec<Fail>, condition: &'static str, reason: impl Into<String>) {
    out.push(Fail {
        condition,
        reason: reason.into(),
    });
}

fn short(sha: &str) -> &str {
    sha.get(..12).unwrap_or(sha)
}

/// The rules and the accounts with push access.
#[derive(Debug, Clone, Copy)]
pub struct Ctx<'a> {
    pub rules: &'a DigestRules,
    pub riders: &'a RiderRules,
    pub collaborators: &'a [String],
}

impl Ctx<'_> {
    pub fn collaborator(&self, login: &str) -> bool {
        self.collaborators.iter().any(|c| same_login(c, login))
    }
}

/// Condition 4, the quick gate, when no run for the head is red (`check`
/// reads that first): a green run of the gate workflow for the head, or a
/// record of the author agent: in the PR body, or in a comment
/// of the account of the author with the `Agent:` id of the PR body. The
/// record of a quick gate takeover (a different agent) is not read.
fn gate_green(f: &Facts, clean: &[Note], author_agent: Option<&str>, ctx: &Ctx<'_>) -> bool {
    let (rr, head) = (ctx.riders, f.pr.head.to_ascii_lowercase());
    if f.runs
        .iter()
        .any(|run| run_green(run, f.pr.number, &head, rr))
    {
        return true;
    }
    let Some(author_agent) = author_agent else {
        return false;
    };
    has_gate_record(&f.pr.body, &head, rr)
        || clean.iter().any(|note| {
            same_login(&note.author, &f.pr.author)
                && ctx.collaborator(&note.author)
                && reviewer_marker(&note.body).is_none()
                && marker_head(&note.body, &rr.audit_marker).is_none()
                && agent_id(&note.body).as_deref() == Some(author_agent)
                && has_gate_record(&note.body, &head, rr)
        })
}

/// True when a record is an audit of this head by a collaborator.
fn is_audit(note: &Note, head: &str, ctx: &Ctx<'_>) -> bool {
    ctx.collaborator(&note.author)
        && marker_head(&note.body, &ctx.riders.audit_marker).as_deref() == Some(head)
}

/// The audits of the head that are not read as a pass, one text each: an
/// audit with a `BLOCKER` or a `SHOULD-FIX` finding, with a verdict that
/// asks for changes or says fail or pre-check, or with no findings line
/// that can be read (crate::digest_riders_text `audit_not_passed`). A
/// review that fails its audit is a pre-check (Camcraft review.md, "Review
/// audit"). The marker names the head and not the review, so condition 2
/// fails for the head; the count of the reviews is not changed. A later
/// audit that passes does not end it, and an audit that a different
/// account edited still holds.
fn failed_audits(notes: &[Note], head: &str, ctx: &Ctx<'_>) -> Vec<String> {
    let audits = notes.iter().filter(|note| is_audit(note, head, ctx));
    audits
        .filter_map(|note| {
            let what = audit_not_passed(&note.body)?;
            Some(format!(
                "review audit not read as a pass: {what} {}",
                note.url
            ))
        })
        .collect()
}

/// Condition 5, a PR under the safety floor: an audit of the head that is
/// read as a pass (crate::digest_riders_text `audit_not_passed`), by an
/// agent that is not the author agent and has no counted review of the
/// head. Without a known author agent no audit counts.
fn audited(
    f: &Facts,
    entry: &Entry,
    clean: &[Note],
    author_agent: Option<&str>,
    ctx: &Ctx<'_>,
) -> bool {
    let head = f.pr.head.to_ascii_lowercase();
    let Some(author_agent) = author_agent else {
        return false;
    };
    clean.iter().any(|note| {
        is_audit(note, &head, ctx)
            && audit_not_passed(&note.body).is_none()
            && agent_id(&note.body).is_some_and(|agent| {
                agent != author_agent && !entry.counted.iter().any(|c| c.agent == agent)
            })
    })
}

/// The train rules: the base, the fix of a red main and a stacked PR.
fn ride(f: &Facts, rr: &RiderRules, out: &mut Vec<Fail>) {
    if f.base != rr.base {
        let base = one_line(&f.base);
        fail(out, "ride", format!("base {base} is not {}", rr.base));
    }
    if let Some(issue) = f.red_main {
        fail(out, "ride", format!("fix of a red main (#{issue})"));
    }
    if f.stacked_unread {
        fail(out, "ride", "stacked: the parent is not read");
    }
    for (parent, state) in &f.parents {
        match state.as_deref() {
            Some("MERGED") => {}
            Some(state) => {
                let state = one_line(state).to_ascii_lowercase();
                fail(out, "ride", format!("stacked on #{parent} ({state})"));
            }
            None => fail(out, "ride", format!("stacked on #{parent} (not read)")),
        }
    }
}

/// Condition 1: open, not a draft, a full head, `MERGEABLE`.
fn open_and_mergeable(f: &Facts, out: &mut Vec<Fail>) {
    if f.state != "OPEN" {
        fail(out, "1", "not open");
    }
    if f.pr.draft {
        fail(out, "1", "draft");
    }
    if !is_sha(&f.pr.head) {
        fail(out, "1", "head not read");
    }
    match f.pr.mergeable.as_str() {
        "MERGEABLE" => {}
        "CONFLICTING" => fail(out, "1", "conflicting"),
        _ => fail(out, "1", "mergeable unknown"),
    }
}

/// Each failed condition of one PR, in the order 1 to 5, then the train
/// rules. An empty list means: the PR is a rider.
pub fn check(f: &Facts, ctx: &Ctx<'_>) -> Vec<Fail> {
    let (rules, rr) = (ctx.rules, ctx.riders);
    let mut out = Vec::new();
    let head = f.pr.head.to_ascii_lowercase();
    open_and_mergeable(f, &mut out);
    let (Some(notes), Some(edits)) = (&f.notes, &f.edits) else {
        fail(&mut out, "2", "reviews and comments not read");
        ride(f, rr, &mut out);
        return out;
    };
    // The author agent is the `Agent:` id of the PR body. A body that a
    // different account edited names no author agent that can be trusted.
    let author_agent = if edits.body_by_other {
        fail(
            &mut out,
            "2",
            "author agent not read: a different account edited the PR body",
        );
        None
    } else {
        agent_id(&f.pr.body)
    };
    let author_agent = author_agent.as_deref();
    // A record counts only when no different account edited it. A finding
    // or a change request holds also when it was edited.
    let clean: Vec<Note> = notes
        .iter()
        .filter(|note| edits.clean(&note.url))
        .cloned()
        .collect();
    // #594: a review of a contributor is read, and counts when a
    // collaborator confirmed it (crate::digest_riders_outside).
    let reviewers = reviewer_accounts(notes, ctx);
    let mut entry = evaluate(
        f.pr.clone(),
        f.reasons.clone(),
        &clean,
        rules,
        &reviewers,
        None,
    );
    let waiting = drop_unconfirmed(&mut entry.counted, &clean, f, ctx);
    let reviews = entry.counted.len() as u64;
    if reviews < u64::from(rules.reviews) {
        let old = entry.old_reviews.first();
        let old = old.map_or_else(String::new, |sha| format!(" (reviewed at {})", short(sha)));
        let waits = waits_text(waiting, ctx);
        fail(
            &mut out,
            "2",
            format!("reviews {reviews}/{} at head{old}{waits}", rules.reviews),
        );
    }
    if open_change_request(&f.pr, notes, &reviewers) {
        fail(&mut out, "2", "change request open");
    }
    // #594: a review with only SHOULD-FIX findings holds no merge.
    for finding in merge_holding_findings(notes, &reviewers, &head, &entry.counted) {
        fail(&mut out, "2", one_line(&finding));
    }
    for audit in failed_audits(notes, &head, ctx) {
        fail(&mut out, "2", one_line(&audit));
    }
    let line_newer_than = labels(f, &entry, &clean, author_agent, ctx, &mut out);
    let p1 = f.reasons.contains(&Reason::P1);
    let two = reviews >= u64::from(rules.p1_reviews);
    if !ctx.collaborator(&f.pr.author) {
        fail(&mut out, "4", "outside PR: no quick gate record counts");
    } else if f
        .runs
        .iter()
        .any(|run| run_red(run, f.pr.number, &head, rr))
    {
        // A red run of the gate workflow for the head wins against each
        // green record, also against a green run of the same head.
        fail(&mut out, "4", "a quick gate run at head is not green");
    } else if f.runs_unread {
        // A run that was not read can be a red run of the head.
        fail(
            &mut out,
            "4",
            "a workflow run that a record names was not read",
        );
    } else if !gate_green(f, &clean, author_agent, ctx) {
        fail(&mut out, "4", "no quick gate record read as green at head");
    }
    if p1 && !two {
        let needed = rules.p1_reviews;
        fail(
            &mut out,
            "4",
            format!("P1: reviews {reviews}/{needed} at head"),
        );
    }
    if !f.files_read {
        fail(&mut out, "5", "file list not read");
    }
    let safety = [Reason::SafetyPath, Reason::SafetyWord, Reason::SafetyUnread];
    let floor = f.reasons.iter().any(|r| safety.contains(r))
        || f.pr.files.iter().any(|file| {
            rr.audit_paths
                .iter()
                .any(|prefix| file.starts_with(prefix.as_str()))
        });
    // Two reviews of a P1 PR replace the audit only when the P1 label was
    // read: an issue that was not read counts as P1 only in doubt.
    let p1_read = p1 && !f.p1_unread;
    if floor && !(p1_read && two) && !audited(f, &entry, &clean, author_agent, ctx) {
        fail(&mut out, "5", "safety floor: no review audit at head");
    }
    let mut why: Vec<String> = f
        .reasons
        .iter()
        .filter(|r| {
            matches!(
                r,
                Reason::Process | Reason::MaintainerPath | Reason::Outside
            )
        })
        .map(Reason::word)
        .collect();
    if let Some(path) = rr
        .word_paths
        .iter()
        .find(|part| f.pr.files.iter().any(|file| file.contains(part.as_str())))
    {
        why.push(format!("path {path}"));
    }
    if line_newer_than.is_some() {
        why.push("hold label removed by the maintainer account".into());
    }
    // His newest line for the head is a merge decision, and it is newer
    // than a hold label that his account removed.
    let has_line = entry.word == Word::Merge
        && line_newer_than.is_none_or(|time| merge_line_after(&clean, f, ctx, time));
    if !why.is_empty() && !has_line {
        let old = match &entry.word {
            Word::OldHead(sha) => format!("; his line is for old head {}", short(sha)),
            _ => String::new(),
        };
        fail(
            &mut out,
            "5",
            format!(
                "no Maintainer: merge line for the head ({}){old}",
                why.join(", ")
            ),
        );
    }
    ride(f, rr, &mut out);
    out
}

#[cfg(test)]
#[path = "digest_riders_eval_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "digest_riders_kind_tests.rs"]
mod kind_tests;

#[cfg(test)]
#[path = "digest_riders_outside_tests.rs"]
mod outside_tests;
