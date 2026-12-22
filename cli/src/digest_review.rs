//! The review reads of `coor digest` (NeoTech/agent-swarm#351): the maintainer's word for the head (NeoTech/Camcraft AGENTS.md "The maintainer's word"), an open GitHub change request and the open findings of a review or a plain comment (Camcraft docs/process/review.md "An open change request wins").

use std::collections::HashMap;

use crate::digest_eval::{same_login, Counted, Note, Pr, Word};
use crate::digest_render::POST_MARKER;
use crate::digest_rules::DigestRules;
use crate::digest_text::{
    findings, is_merge_decision, maintainer_lines, reviewer_marker, Findings,
};

/// The maintainer's word for the head, from the newest `Maintainer:` line
/// of his account for this PR. Notes are in time order.
pub fn maintainer_word(notes: &[Note], pr: u64, head: &str, rules: &DigestRules) -> Word {
    let lines: Vec<_> = notes
        .iter()
        .filter(|note| same_login(&note.author, &rules.maintainer))
        // A posted digest holds prefilled lines: they are not his word.
        .filter(|note| !note.body.trim_start().starts_with(POST_MARKER))
        .flat_map(|note| maintainer_lines(&note.body, pr))
        .collect();
    let head = head.to_ascii_lowercase();
    if let Some(line) = lines.iter().rev().find(|line| line.head == head) {
        return if is_merge_decision(&line.decision, &rules.merge_decisions) {
            Word::Merge
        } else {
            Word::ForHead(line.decision.clone())
        };
    }
    lines
        .last()
        .map_or(Word::None, |line| Word::OldHead(line.head.clone()))
}

/// True when the last deciding review (approve or change request) of a
/// collaborator other than the author requests changes.
pub fn open_change_request(pr: &Pr, notes: &[Note], collaborators: &[String]) -> bool {
    let mut last: HashMap<String, bool> = HashMap::new();
    for note in notes {
        let deciding = note.state == "APPROVED" || note.state == "CHANGES_REQUESTED";
        if deciding
            && !same_login(&note.author, &pr.author)
            && collaborators.iter().any(|c| same_login(c, &note.author))
        {
            last.insert(
                note.author.to_ascii_lowercase(),
                note.state == "CHANGES_REQUESTED",
            );
        }
    }
    last.values().any(|open| *open)
}

/// The review notes with open findings, one text each: a note of a
/// collaborator whose first line is the marker of a head, with a
/// `BLOCKER` or a `SHOULD-FIX` finding (a plain comment is enough; a GitHub
/// `CHANGES_REQUESTED` state is not necessary), or with a `Not built`
/// verdict (shown as `not built - maintainer look`). It ends only when a clean
/// counted review of a different (the current) head comes later. A
/// withdrawal in a comment is not read: in doubt, it stays open.
pub fn open_findings(
    notes: &[Note],
    collaborators: &[String],
    head: &str,
    counted: &[Counted],
) -> Vec<String> {
    findings_where(notes, collaborators, head, counted, Findings::any)
}

/// [`open_findings`], but only the findings that hold a merge (#594): a
/// `BLOCKER`, a `Not built` verdict, or findings that cannot be read. A
/// review with only `SHOULD-FIX` findings is a clean review (Camcraft
/// docs/process/review.md: only a `BLOCKER` is a change request).
pub fn merge_holding_findings(
    notes: &[Note],
    collaborators: &[String],
    head: &str,
    counted: &[Counted],
) -> Vec<String> {
    findings_where(notes, collaborators, head, counted, Findings::stops_count)
}

fn findings_where(
    notes: &[Note],
    collaborators: &[String],
    head: &str,
    counted: &[Counted],
    holds: fn(Findings) -> bool,
) -> Vec<String> {
    let mut out = Vec::new();
    for note in notes {
        let Some(sha) = reviewer_marker(&note.body) else {
            continue;
        };
        if !collaborators.iter().any(|c| same_login(c, &note.author)) {
            continue;
        }
        let found = findings(&note.body);
        if !holds(found) {
            continue;
        }
        let ended = sha != head && counted.iter().any(|c| c.at > note.at);
        if ended {
            continue;
        }
        let short = sha.get(..12).unwrap_or(&sha);
        out.push(if found.not_built {
            format!("{} at {short} {}", found.describe(), note.url)
        } else {
            format!(
                "findings open at {short}: {} {}",
                found.describe(),
                note.url
            )
        });
    }
    out
}
