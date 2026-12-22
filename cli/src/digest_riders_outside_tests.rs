//! Tests of the review of a contributor in `coor digest --riders` (NeoTech/agent-swarm#594, row 1): it counts only after a collaborator set `clean-head`, and its findings hold.

use super::tests::{fails, note, rider, HEAD, OTHER};
use super::*;

/// A clean review of the head by the agent `ext-1` of the account `guest`,
/// which has no push access (the form of NeoTech/Camcraft#8004,
/// issuecomment-7925555560).
fn outside(head: &str, line: &str, at: i64) -> Note {
    let body =
        format!("<!-- pr-reviewer: {head} -->\nAgent: ext-1 · guest\nReady to merge\n{line}");
    note("guest", body, "u/ext", at)
}

const CLEAN: &str = "Findings: 0 BLOCKER, 0 SHOULD-FIX, 2 NIT (both carried over from the review of `fdff72e3b8`, still open, non-blocking)";

fn label(added: bool, actor: &str, at: i64) -> LabelEvent {
    LabelEvent {
        label: "clean-head".into(),
        added,
        actor: actor.into(),
        at,
    }
}

/// A PR whose only review is the review of the contributor at time 100.
fn only_outside(events: Vec<LabelEvent>, listed: bool) -> Facts {
    let mut f = rider();
    f.notes = Some(vec![outside(HEAD, CLEAN, 100)]);
    f.events = Some(events);
    if listed {
        f.pr.labels.push("clean-head".into());
    }
    f
}

#[test]
fn a_review_of_a_contributor_counts_after_the_clean_head_of_a_collaborator() {
    let rider = fails(only_outside(vec![label(true, "mkinney", 150)], true));
    assert!(rider.is_empty(), "{rider:?}");
}

#[test]
fn a_review_of_a_contributor_does_not_count_without_that_label() {
    let waits = [
        "2 reviews 0/1 at head (1 review of a contributor waits for clean-head of a collaborator)",
    ];
    // No label.
    assert_eq!(fails(only_outside(Vec::new(), false)), waits);
    // The label is older than the review: it confirmed a different record.
    assert_eq!(
        fails(only_outside(vec![label(true, "mkinney", 50)], true)),
        waits
    );
    // The contributor cannot confirm its own review.
    assert_eq!(
        fails(only_outside(vec![label(true, "guest", 150)], true)),
        waits
    );
    // The label was removed again, or the PR list does not show it.
    let removed = vec![label(true, "mkinney", 150), label(false, "mkinney", 160)];
    assert_eq!(fails(only_outside(removed, true)), waits);
    assert_eq!(
        fails(only_outside(vec![label(true, "mkinney", 150)], false)),
        waits
    );
    // A contributor does not review the PR of its own account.
    let mut own = only_outside(vec![label(true, "mkinney", 150)], true);
    own.pr.author = "guest".into();
    let own = fails(own);
    assert!(own.contains(&waits[0].to_string()), "{own:?}");
}

#[test]
fn a_finding_of_a_contributor_holds_as_a_finding_of_a_collaborator() {
    let confirmed = || vec![label(true, "mkinney", 300)];
    let mut blocker = rider();
    blocker.events = Some(confirmed());
    blocker.pr.labels.push("clean-head".into());
    let line = "Findings: 1 BLOCKER, 0 SHOULD-FIX, 0 NIT";
    blocker
        .notes
        .get_or_insert_with(Vec::new)
        .push(outside(HEAD, line, 200));
    assert_eq!(
        fails(blocker),
        ["2 findings open at c0bc61782fc9: 1 BLOCKER, 0 SHOULD-FIX u/ext"]
    );
    // A clean review of an old head by a contributor is not a review of
    // this head.
    let mut old = only_outside(confirmed(), true);
    old.notes = Some(vec![outside(OTHER, CLEAN, 100)]);
    assert_eq!(
        fails(old),
        ["2 reviews 0/1 at head (reviewed at 4ebf175a3540)"]
    );
}
