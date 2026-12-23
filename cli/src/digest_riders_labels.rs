//! Condition 3 of `coor digest --riders` (NeoTech/agent-swarm#535): the hold labels and their label events, by NeoTech/Camcraft docs/process/merge.md ("Merge loop conditions", item 3) and docs/process/pull-requests.md ("Review labels", the "Removed by" column); a removal that is not proved is void.

use crate::digest_eval::{
    agent_id, is_merge_decision, maintainer_lines, reviewer_marker, same_login, Entry, Note, Word,
};
use crate::digest_render::POST_MARKER;
use crate::digest_riders_eval::{Ctx, Facts, Fail, LabelEvent};
use crate::error::one_line;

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

/// True when the maintainer account wrote a `Maintainer:` line with a merge
/// decision for this head after the time `after`, in a clear place (#616).
/// `clean` holds only the records that no different account edited.
pub fn merge_line_after(clean: &[Note], f: &Facts, ctx: &Ctx<'_>, after: i64) -> bool {
    let head = f.pr.head.to_ascii_lowercase();
    clean.iter().any(|note| {
        note.at > after
            && same_login(&note.author, &ctx.rules.maintainer)
            && !note.body.trim_start().starts_with(POST_MARKER)
            && maintainer_lines(&note.body, f.pr.number)
                .iter()
                .any(|line| {
                    line.clear
                        && line.head == head
                        && is_merge_decision(&line.decision, &ctx.rules.merge_decisions)
                })
    })
}

/// Condition 3: no hold label, and no void removal of one. `author_agent`
/// is the `Agent:` id of a PR body that no different account edited. The
/// answer is `Some(time)` when the maintainer account removed a hold label:
/// then the PR needs his merge line for the head, newer than that time (the
/// time when the label was set).
pub fn labels(
    f: &Facts,
    entry: &Entry,
    clean: &[Note],
    author_agent: Option<&str>,
    ctx: &Ctx<'_>,
    out: &mut Vec<Fail>,
) -> Option<i64> {
    let (rules, rr) = (ctx.rules, ctx.riders);
    let mut fail = |reason: String| {
        out.push(Fail {
            condition: "3",
            reason,
        })
    };
    for label in rules.wait_labels.iter().chain(&rules.block_labels) {
        if f.pr.labels.iter().any(|l| l.eq_ignore_ascii_case(label)) {
            fail(format!("label {label}"));
        }
    }
    let Some(events) = &f.events else {
        fail("label events not read".into());
        return None;
    };
    // The label events are read after the PR list. A hold label whose last
    // event is an addition holds also when the PR list does not show it.
    for label in rules.wait_labels.iter().chain(&rules.block_labels) {
        let listed = f.pr.labels.iter().any(|l| l.eq_ignore_ascii_case(label));
        let last = events
            .iter()
            .rev()
            .find(|e| e.label.eq_ignore_ascii_case(label));
        if !listed && last.is_some_and(|e| e.added) {
            fail(format!("label {label} (added after the PR list)"));
        }
    }
    let maintainer = |login: &str| same_login(login, &rules.maintainer);
    let void =
        |label: &str, actor: &str| format!("removal of {label} by {} is void", one_line(actor));
    let mut newer_than: Option<i64> = None;
    let mut needs_line = |time: i64| newer_than = Some(newer_than.map_or(time, |t| t.max(time)));
    for label in &rr.maintainer_removes {
        match removal(events, label) {
            Some((last, set)) if maintainer(&last.actor) => {
                needs_line(set.map_or(last.at, |set| set.at));
            }
            Some((last, _)) => fail(void(label, &last.actor)),
            None => {}
        }
    }
    for label in &rr.setter_removes {
        let Some((last, set)) = removal(events, label) else {
            continue;
        };
        // Without the event that set the label, its setter is not known.
        let Some(set) = set else {
            fail(void(label, &last.actor));
            continue;
        };
        if maintainer(&last.actor) {
            needs_line(set.at);
            continue;
        }
        // The setter is the maintainer or the author agent (the label
        // table). The author agent removes its own label: the same account
        // set and removed it, the PR has no line of the maintainer, and a
        // comment of that account after the removal names the label and
        // has the `Agent:` id of the PR body. The comment that set the
        // label is older than the removal and is not this record.
        let named = label.to_ascii_lowercase();
        let by_setter = same_login(&last.actor, &set.actor)
            && !maintainer(&set.actor)
            && entry.word == Word::None
            && author_agent.is_some_and(|id| {
                clean.iter().any(|note| {
                    note.at >= last.at
                        && same_login(&note.author, &set.actor)
                        && ctx.collaborator(&note.author)
                        && reviewer_marker(&note.body).is_none()
                        && agent_id(&note.body).as_deref() == Some(id)
                        && note.body.to_ascii_lowercase().contains(&named)
                })
            });
        if !by_setter {
            fail(void(label, &last.actor));
        }
    }
    newer_than
}
