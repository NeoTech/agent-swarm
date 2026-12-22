//! Audit and reviewer independence for `coor digest --help-wanted` (NeoTech/agent-swarm#529): the `<!-- review-audit: <sha> -->` marker of NeoTech/Camcraft docs/process/review.md (Audit marker), its failed verdict, and the counted reviewers by agent id or GitHub account.

use crate::digest_eval::{safety_path_hit, same_login, Counted, Note, Pr};
use crate::digest_help_eval::CallerIdentity;
use crate::digest_rules::DigestRules;
use crate::digest_text::{agent_id, audit_marker, has_blocker, reviewer_marker};

/// The GitHub accounts that wrote the counted reviews at `head`: a clean
/// collaborator review whose agent id is one of `counted`.
pub fn counted_accounts<'a>(
    notes: &'a [Note],
    collaborators: &[String],
    head: &str,
    counted: &[Counted],
) -> Vec<&'a str> {
    notes
        .iter()
        .filter(|n| {
            reviewer_marker(&n.body).as_deref() == Some(head)
                && collaborators.iter().any(|c| same_login(c, &n.author))
                && n.state != "CHANGES_REQUESTED"
                && !has_blocker(&n.body)
                && agent_id(&n.body).is_some_and(|a| counted.iter().any(|c| c.agent == a))
        })
        .map(|n| n.author.as_str())
        .collect()
}

/// True when the file list puts a PR under the safety floor: a path of
/// `safety_paths`, or a path of `audit_paths` of `[riders]` (a PR there
/// merges only after its review audit; #588).
pub fn floor_path_hit(pr: &Pr, rules: &DigestRules) -> bool {
    let audit_paths = rules.riders.as_ref().map(|r| r.audit_paths.as_slice());
    safety_path_hit(pr, rules)
        || audit_paths.is_some_and(|paths| {
            pr.files
                .iter()
                .any(|file| paths.iter().any(|prefix| file.starts_with(prefix.as_str())))
        })
}

/// Remove an ordered-list prefix (`1.` or `1)`) from the start of a line.
fn strip_list_marker(line: &str) -> &str {
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() < line.len() {
        if let Some(after) = rest.strip_prefix(['.', ')']) {
            return after.trim_start();
        }
    }
    line
}

/// The words of a verdict in lower case. An empty word is a clause break
/// (punctuation), so a negation does not reach over it.
fn clause_words(text: &str) -> Vec<&str> {
    text.split_whitespace()
        .flat_map(|part| part.split(|c: char| !c.is_ascii_alphanumeric()))
        .collect()
}

/// True when the verdict (the text after the word `verdict`) fails the
/// audit: `fail...`, `reject...`, `rework...` or `changes` without a negation
/// in front (`no changes requested`, `0 failed`, `not a rejection`), a negated
/// pass (`not clean`, `not a pass`, `not yet clean`), or a `no` alone
/// (`Clean? No.`). `changes` with a negation right after it is no failure
/// (`changes no label`, `changes nothing`). In doubt the audit failed: the PR then stays in the list
/// for one more audit. Only the verb `rejects` after a pass word at the start
/// is no failure (`pass, the parser rejects bad input`).
fn verdict_failed(verdict: &str) -> bool {
    const FAIL: [&str; 3] = ["fail", "reject", "rework"];
    // Words that can stand between `not` and the pass word.
    const BETWEEN: [&str; 6] = ["a", "an", "the", "yet", "fully", "quite"];
    const NEGATION: [&str; 5] = ["no", "not", "without", "0", "zero"];
    const FILLER: [&str; 9] = [
        "a", "an", "any", "code", "further", "more", "other", "test", "tests",
    ];
    const PASS: [&str; 8] = [
        "approved", "built", "clean", "ok", "pass", "passed", "passing", "ready",
    ];
    // A negation right after `changes`.
    const AFTER: [&str; 3] = ["no", "not", "nothing"];
    let words = clause_words(verdict);
    let starts_with_pass = words
        .iter()
        .find(|w| !w.is_empty())
        .is_some_and(|w| PASS.contains(w));
    words.iter().enumerate().any(|(at, word)| {
        let next = words.get(at + 1).copied().unwrap_or("");
        match *word {
            "no" if next.is_empty() || PASS.contains(&next) => true,
            "not" => words
                .iter()
                .skip(at + 1)
                .find(|w| !BETWEEN.contains(w))
                .is_some_and(|w| PASS.contains(w)),
            "rejects" if starts_with_pass => false,
            // #603: `this audit changes no label`.
            "changes" if AFTER.contains(&next) => false,
            _ if *word == "changes" || FAIL.iter().any(|f| word.starts_with(f)) => {
                let before = words
                    .get(..at)
                    .unwrap_or_default()
                    .iter()
                    .rfind(|w| !FILLER.contains(w));
                !before.is_some_and(|w| NEGATION.contains(w))
            }
            _ => false,
        }
    })
}

/// True when an audit text says that the audit failed: an own line (not in
/// a code block or a `>` quote, after a list prefix such as `-` or `1.`)
/// that starts with `BLOCKER`, or a `Verdict` line that fails the audit
/// ([`verdict_failed`]). A failed audit makes its review a pre-check
/// (Camcraft review.md), so it does not clear the PR.
pub fn audit_failed(text: &str) -> bool {
    let mut fenced = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced || line.starts_with('>') {
            continue;
        }
        let plain: String = line
            .chars()
            .filter(|c| !matches!(c, '*' | '_' | '`'))
            .collect::<String>()
            .to_ascii_lowercase();
        let plain = strip_list_marker(plain.trim_start_matches(['-', '+', '#', ' ']));
        if plain.starts_with("blocker") {
            return true;
        }
        if plain.strip_prefix("verdict").is_some_and(verdict_failed) {
            return true;
        }
    }
    false
}

/// True when an independent collaborator wrote a passing audit for `head`.
/// The auditor is not the author and not a counted reviewer: by agent id
/// when the audit has an `Agent:` line, and by GitHub account when the PR
/// or the audit has no agent id.
pub fn has_valid_audit(
    pr: &Pr,
    notes: &[Note],
    collaborators: &[String],
    head: &str,
    counted: &[Counted],
) -> bool {
    let author_agent = agent_id(&pr.body);
    let accounts = counted_accounts(notes, collaborators, head, counted);
    notes.iter().any(|note| {
        if audit_marker(&note.body).as_deref() != Some(head) || audit_failed(&note.body) {
            return false;
        }
        if !collaborators.iter().any(|c| same_login(c, &note.author)) {
            return false;
        }
        // Without an Agent: line on the PR, the author's account is the
        // author: its audit is a self-audit for each agent id.
        if author_agent.is_none() && same_login(&note.author, &pr.author) {
            return false;
        }
        if let Some(auditor) = agent_id(&note.body) {
            author_agent.as_deref() != Some(auditor.as_str())
                && !counted.iter().any(|c| c.agent == auditor)
        } else {
            author_agent.is_none() && !accounts.iter().any(|acc| same_login(acc, &note.author))
        }
    })
}

/// True when the caller wrote one of the counted reviews at `head`: by agent
/// id, or by GitHub account when the caller has no agent id.
pub fn caller_in_counted(
    caller: &CallerIdentity,
    notes: &[Note],
    collaborators: &[String],
    head: &str,
    counted: &[Counted],
) -> bool {
    if let Some(me) = caller.agent.as_deref() {
        return counted.iter().any(|c| c.agent == me);
    }
    caller.account.as_deref().is_some_and(|login| {
        counted_accounts(notes, collaborators, head, counted)
            .iter()
            .any(|acc| same_login(acc, login))
    })
}
