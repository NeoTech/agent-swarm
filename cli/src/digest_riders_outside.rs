//! The review of a contributor for `coor digest --riders` (NeoTech/agent-swarm#594): it counts after a collaborator confirmed it with the reviewed label (NeoTech/Camcraft docs/process/review.md, "Only collaborators' reviews count", condition 1).

use crate::digest_eval::{reviewer_marker, same_login, Counted, Note};
use crate::digest_riders_eval::{Ctx, Facts};

/// The accounts whose review records are read: the collaborators and, when
/// the rules name a confirming label, each account that wrote a record with
/// the review marker. A finding of a contributor then holds as a finding
/// of a collaborator does. Without the label only the collaborators are
/// read.
pub(crate) fn reviewer_accounts(notes: &[Note], ctx: &Ctx<'_>) -> Vec<String> {
    let mut out = ctx.collaborators.to_vec();
    if ctx.riders.outside_review_label.is_none() {
        return out;
    }
    for note in notes {
        let known = out.iter().any(|login| same_login(login, &note.author));
        if !known && !note.author.is_empty() && reviewer_marker(&note.body).is_some() {
            out.push(note.author.clone());
        }
    }
    out
}

/// Removes each counted review of an account that is not a collaborator
/// and that no collaborator confirmed, and gives their number. Such a
/// review is confirmed when each of these is true: its account is not the
/// account of the PR author; the PR has the confirming label; the last
/// event of that label is an addition by a collaborator; and that event is
/// not older than the review. The review names the head, so a label that
/// is newer than the review is also newer than the head. In doubt (the
/// events were not read, the record is not found) the review does not
/// count.
pub(crate) fn drop_unconfirmed(
    counted: &mut Vec<Counted>,
    notes: &[Note],
    f: &Facts,
    ctx: &Ctx<'_>,
) -> usize {
    let before = counted.len();
    counted.retain(|review| {
        let Some(note) = notes.iter().find(|note| note.url == review.url) else {
            return false;
        };
        ctx.collaborator(&note.author)
            || (!same_login(&note.author, &f.pr.author) && confirmed(review.at, f, ctx))
    });
    before.saturating_sub(counted.len())
}

/// The text for the review count when reviews of contributors wait.
pub(crate) fn waits_text(waiting: usize, ctx: &Ctx<'_>) -> String {
    let label = ctx.riders.outside_review_label.as_deref().unwrap_or("");
    match waiting {
        0 => String::new(),
        1 => format!(" (1 review of a contributor waits for {label} of a collaborator)"),
        n => format!(" ({n} reviews of contributors wait for {label} of a collaborator)"),
    }
}

fn confirmed(reviewed_at: i64, f: &Facts, ctx: &Ctx<'_>) -> bool {
    let (Some(label), Some(events)) = (&ctx.riders.outside_review_label, &f.events) else {
        return false;
    };
    let listed = f.pr.labels.iter().any(|l| l.eq_ignore_ascii_case(label));
    let last = events
        .iter()
        .filter(|event| event.label.eq_ignore_ascii_case(label))
        .max_by_key(|event| event.at);
    listed
        && last.is_some_and(|event| {
            event.added && ctx.collaborator(&event.actor) && event.at >= reviewed_at
        })
}
