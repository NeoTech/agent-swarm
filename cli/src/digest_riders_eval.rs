//! The decision part of `coor digest --riders` (NeoTech/agent-swarm#535): merge loop conditions 1 to 5, the "do not ride" list and the stacked rule of NeoTech/Camcraft docs/process/merge.md ("Merge loop conditions", "Train riders") for one PR on its exact head; each fact that was not read is a failed condition.

use std::collections::HashSet;

use crate::digest_eval::{
    agent_id, evaluate, is_sha, open_change_request, open_findings, reviewer_marker, same_login,
    Entry, Note, Pr, Reason, Word,
};
use crate::digest_riders_text::{has_gate_record, marker_head, run_green, GateRun};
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
    /// Each parent of a stacked PR with its state (`None`: not read).
    pub parents: Vec<(u64, Option<String>)>,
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

fn has_label(pr: &Pr, name: &str) -> bool {
    pr.labels.iter().any(|l| l.eq_ignore_ascii_case(name))
}

fn short(sha: &str) -> &str {
    sha.get(..12).unwrap_or(sha)
}

/// The last event of a label when it is a removal, with the event that set
/// the label before it.
fn removal<'a>(
    events: &'a [LabelEvent],
    label: &str,
) -> Option<(&'a LabelEvent, Option<&'a LabelEvent>)> {
    let mut of_label = events
        .iter()
        .filter(|e| e.label.eq_ignore_ascii_case(label))
        .rev();
    let last = of_label.next().filter(|e| !e.added)?;
    Some((last, of_label.find(|e| e.added)))
}

/// Condition 3: no hold label, and no void removal of one. The answer is
/// true when a removal by the maintainer account needs his line for the head.
fn labels(f: &Facts, entry: &Entry, clean: &[Note], ctx: &Ctx<'_>, out: &mut Vec<Fail>) -> bool {
    let (rules, rr) = (ctx.rules, ctx.riders);
    for label in rules.wait_labels.iter().chain(&rules.block_labels) {
        if has_label(&f.pr, label) {
            fail(out, "3", format!("label {label}"));
        }
    }
    let Some(events) = &f.events else {
        fail(out, "3", "label events not read");
        return false;
    };
    let mut needs_word = false;
    for label in &rr.maintainer_removes {
        match removal(events, label) {
            Some((last, _)) if same_login(&last.actor, &rules.maintainer) => needs_word = true,
            Some((last, _)) => fail(
                out,
                "3",
                format!("removal of {label} by {} is void", one_line(&last.actor)),
            ),
            None => {}
        }
    }
    let author_agent = agent_id(&f.pr.body);
    for label in &rr.setter_removes {
        let Some((last, set)) = removal(events, label) else {
            continue;
        };
        if entry.word == Word::Merge {
            continue;
        }
        if same_login(&last.actor, &rules.maintainer) {
            needs_word = true;
            continue;
        }
        // The setter is the maintainer or the author agent. With no line of
        // the maintainer on the PR, a comment of the author agent that
        // names the label, after the label was set, is its removal record.
        let by_setter = set.is_some_and(|set| {
            !same_login(&set.actor, &rules.maintainer)
                && entry.word == Word::None
                && author_agent.is_some()
                && clean.iter().any(|note| {
                    note.at >= set.at
                        && ctx.collaborator(&note.author)
                        && reviewer_marker(&note.body).is_none()
                        && agent_id(&note.body) == author_agent
                        && note
                            .body
                            .to_ascii_lowercase()
                            .contains(&label.to_ascii_lowercase())
                })
        });
        if !by_setter {
            fail(
                out,
                "3",
                format!("removal of {label} has no Agent: comment of its setter and no Maintainer: line for the head"),
            );
        }
    }
    needs_word
}

/// Condition 4, the quick gate: a green run of the gate workflow for the
/// head, or a record line in the PR body or in a comment with an `Agent:`
/// line of an agent that has no counted review of the head.
fn gate_green(f: &Facts, entry: &Entry, clean: &[Note], edits: &Edits, ctx: &Ctx<'_>) -> bool {
    let (rr, head) = (ctx.riders, f.pr.head.to_ascii_lowercase());
    if f.runs
        .iter()
        .any(|run| run_green(run, f.pr.number, &head, rr))
    {
        return true;
    }
    let body = !edits.body_by_other
        && agent_id(&f.pr.body).is_some()
        && has_gate_record(&f.pr.body, &head, rr);
    body || clean.iter().any(|note| {
        ctx.collaborator(&note.author)
            && reviewer_marker(&note.body).is_none()
            && marker_head(&note.body, &rr.audit_marker).is_none()
            && agent_id(&note.body)
                .is_some_and(|agent| !entry.counted.iter().any(|c| c.agent == agent))
            && has_gate_record(&note.body, &head, rr)
    })
}

/// Condition 5, a safety PR: an audit of the head by an agent that is not
/// the author agent and has no counted review of the head.
fn audited(f: &Facts, entry: &Entry, clean: &[Note], ctx: &Ctx<'_>) -> bool {
    let head = f.pr.head.to_ascii_lowercase();
    let author_agent = agent_id(&f.pr.body);
    clean.iter().any(|note| {
        ctx.collaborator(&note.author)
            && marker_head(&note.body, &ctx.riders.audit_marker).as_deref() == Some(head.as_str())
            && !(author_agent.is_none() && same_login(&note.author, &f.pr.author))
            && agent_id(&note.body).is_some_and(|agent| {
                author_agent.as_deref() != Some(agent.as_str())
                    && !entry.counted.iter().any(|c| c.agent == agent)
            })
    })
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

/// The train rules: the base, the fix of a red main and a stacked PR.
fn ride(f: &Facts, rr: &RiderRules, out: &mut Vec<Fail>) {
    if f.base != rr.base {
        let base = one_line(&f.base);
        fail(out, "ride", format!("base {base} is not {}", rr.base));
    }
    if let Some(issue) = f.red_main {
        fail(out, "ride", format!("fix of a red main (#{issue})"));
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

/// Each failed condition of one PR, in the order 1 to 5, then the train
/// rules. An empty list means: the PR is a rider.
pub fn check(f: &Facts, ctx: &Ctx<'_>) -> Vec<Fail> {
    let (rules, rr) = (ctx.rules, ctx.riders);
    let mut out = Vec::new();
    let head = f.pr.head.to_ascii_lowercase();
    if f.state != "OPEN" {
        fail(&mut out, "1", "not open");
    }
    if f.pr.draft {
        fail(&mut out, "1", "draft");
    }
    if !is_sha(&head) {
        fail(&mut out, "1", "head not read");
    }
    match f.pr.mergeable.as_str() {
        "MERGEABLE" => {}
        "CONFLICTING" => fail(&mut out, "1", "conflicting"),
        _ => fail(&mut out, "1", "mergeable unknown"),
    }
    let (Some(notes), Some(edits)) = (&f.notes, &f.edits) else {
        fail(&mut out, "2", "reviews and comments not read");
        ride(f, rr, &mut out);
        return out;
    };
    // A record counts only when no different account edited it. A finding
    // or a change request holds also when it was edited.
    let clean: Vec<Note> = notes
        .iter()
        .filter(|note| edits.clean(&note.url))
        .cloned()
        .collect();
    let entry = evaluate(
        f.pr.clone(),
        f.reasons.clone(),
        &clean,
        rules,
        ctx.collaborators,
        None,
    );
    let reviews = entry.counted.len() as u64;
    if reviews < u64::from(rules.reviews) {
        let old = entry.old_reviews.first();
        let old = old.map_or_else(String::new, |sha| format!(" (reviewed at {})", short(sha)));
        fail(
            &mut out,
            "2",
            format!("reviews {reviews}/{} at head{old}", rules.reviews),
        );
    }
    if open_change_request(&f.pr, notes, ctx.collaborators) {
        fail(&mut out, "2", "change request open");
    }
    for finding in open_findings(notes, ctx.collaborators, &head, &entry.counted) {
        fail(&mut out, "2", one_line(&finding));
    }
    let needs_word = labels(f, &entry, &clean, ctx, &mut out);
    let p1 = f.reasons.contains(&Reason::P1);
    let two = reviews >= u64::from(rules.p1_reviews);
    if !ctx.collaborator(&f.pr.author) {
        fail(&mut out, "4", "outside PR: no quick gate record counts");
    } else if !gate_green(f, &entry, &clean, edits, ctx) {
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
    if f.reasons.iter().any(|r| safety.contains(r))
        && !(p1 && two)
        && !audited(f, &entry, &clean, ctx)
    {
        fail(&mut out, "5", "safety PR: no review audit at head");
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
    if needs_word {
        why.push("hold label removed by the maintainer account".into());
    }
    if !why.is_empty() && entry.word != Word::Merge {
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
