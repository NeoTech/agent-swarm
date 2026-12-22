//! Two settings of the digest rules for `coor digest --help-wanted` (NeoTech/agent-swarm#601): `outside_reviews` reads the review record of an account without push access, and `failed_audit_voids_review` drops a review that failed its audit. Both are off unless the rules file of the repository turns them on; the built-in Camcraft profile does (NeoTech/Camcraft docs/process/review.md, "Only collaborators' reviews count" and "Review audit").

use std::collections::HashMap;

use crate::digest::Gh;
use crate::digest_eval::{collect_reviews, findings, same_login, Counted, Note, Pr};
use crate::digest_github::read_notes;
use crate::digest_help_audit::audit_failed;
use crate::digest_help_eval::{evaluate_with, CallerIdentity, WantedEntry, WantedFilter};
use crate::digest_riders_github::read_edits;
use crate::digest_rules::DigestRules;
use crate::digest_text::{agent_id, audit_marker, reviewer_marker};
use crate::error::CoorError;

fn listed(accounts: &[String], login: &str) -> bool {
    accounts.iter().any(|account| same_login(account, login))
}

/// True for a record with the review marker of an account without push
/// access.
fn outside(note: &Note, collaborators: &[String]) -> bool {
    reviewer_marker(&note.body).is_some() && !listed(collaborators, &note.author)
}

/// The comments and reviews of a PR. With `outside_reviews`, a review
/// record of an account without push access stays only when each of these
/// is true: the account is not the account of the PR author; GitHub lists
/// the record and no different account edited it (one more read, only for
/// a PR that has such a record, tried two times); and its findings can be
/// read. Each other such record is removed: it is not read, as before
/// this setting. Without the setting the notes are not changed.
pub(crate) fn read_notes_checked(
    repo: &str,
    pr: &Pr,
    collaborators: &[String],
    rules: &DigestRules,
    gh: Gh<'_>,
) -> Result<Vec<Note>, CoorError> {
    let mut notes = read_notes(repo, pr.number, gh)?;
    if !rules.outside_reviews || !notes.iter().any(|note| outside(note, collaborators)) {
        return Ok(notes);
    }
    let edits = read_edits(repo, pr.number, gh)
        .or_else(|_| read_edits(repo, pr.number, gh))
        .ok();
    notes.retain(|note| {
        !outside(note, collaborators)
            || (!note.author.is_empty()
                && !same_login(&note.author, &pr.author)
                && edits.as_ref().is_some_and(|edits| edits.clean(&note.url))
                && !findings(&note.body).unreadable)
    });
    Ok(notes)
}

/// The accounts whose review records are read: the collaborators and, with
/// `outside_reviews`, the account of each review record that
/// [`read_notes_checked`] kept.
fn reviewers(notes: &[Note], collaborators: &[String], rules: &DigestRules) -> Vec<String> {
    let mut out = collaborators.to_vec();
    if rules.outside_reviews {
        for note in notes.iter().filter(|note| outside(note, collaborators)) {
            if !listed(&out, &note.author) {
                out.push(note.author.clone());
            }
        }
    }
    out
}

/// `evaluate_candidate` of crate::digest_help_eval, with the review
/// records of the accounts of [`reviewers`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate(
    pr: Pr,
    notes: &[Note],
    rules: &DigestRules,
    collaborators: &[String],
    issue_labels: &HashMap<u64, Vec<String>>,
    caller: &CallerIdentity,
    filter: &WantedFilter,
    is_safety: bool,
    now: i64,
) -> Result<Option<WantedEntry>, CoorError> {
    let read = reviewers(notes, collaborators, rules);
    let who = (collaborators, read.as_slice());
    evaluate_with(
        pr,
        notes,
        rules,
        who,
        issue_labels,
        caller,
        filter,
        is_safety,
        now,
    )
}

/// Drops each review of `head` that is not newer than the newest audit of
/// `head`, when that audit failed, and says if a counted review was dropped.
/// An audit is a record of a collaborator with the audit marker of `head`;
/// it failed when crate::digest_help_audit `audit_failed` reads it so. The
/// audit of the author agent (or, with no `Agent:` line on the PR, of the
/// account of the author) is not an audit. A later audit that passes ends
/// the failed one: the review that it audits counts again. The marker names
/// the head and not the review, so each review of the head before a failed
/// audit is dropped. The reviews are counted again without the dropped
/// records, so a newer review counts also from an agent whose older review
/// failed the audit (#604).
pub(crate) fn void_by_failed_audit(
    counted: &mut Vec<Counted>,
    pr: &Pr,
    notes: &[Note],
    (collaborators, reviewers): (&[String], &[String]),
    head: &str,
) -> bool {
    let author_agent = agent_id(&pr.body);
    let own = |note: &Note| match (&author_agent, agent_id(&note.body)) {
        (Some(author), Some(auditor)) => *author == auditor,
        (None, _) => same_login(&note.author, &pr.author),
        (Some(_), None) => false,
    };
    let newest = notes
        .iter()
        .filter(|note| {
            audit_marker(&note.body).as_deref() == Some(head)
                && listed(collaborators, &note.author)
                && !own(note)
        })
        .max_by_key(|note| note.at);
    let Some(failed) = newest.filter(|note| audit_failed(&note.body)) else {
        return false;
    };
    let dropped =
        |note: &Note| note.at <= failed.at && reviewer_marker(&note.body).as_deref() == Some(head);
    let kept: Vec<Note> = notes.iter().filter(|n| !dropped(n)).cloned().collect();
    let (fresh, _) = collect_reviews(pr, &kept, reviewers);
    // `counted` has one record of each agent, not always its newest: a
    // review was voided when an agent of before has no review left.
    let voided = counted
        .iter()
        .any(|old| !fresh.iter().any(|new| new.agent == old.agent));
    *counted = fresh;
    voided
}

/// The end of the reason of a `review` entry after [`void_by_failed_audit`].
pub(crate) fn void_text(voided: bool) -> &'static str {
    if voided {
        "; a review failed its audit: a new counted review is needed"
    } else {
        ""
    }
}

#[cfg(test)]
#[path = "digest_help_outside_tests.rs"]
mod tests;
