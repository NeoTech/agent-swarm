//! The decision part of `coor digest` (NeoTech/agent-swarm#351): the wait reasons, the counted reviews at the head, the `Maintainer:` line and the ready mark of each open PR, by the rules of NeoTech/Camcraft docs/process/merge.md (merge loop conditions 1 to 5) and the merge-ready skill.

use std::collections::HashMap;

use crate::digest_render::POST_MARKER;
use crate::digest_rules::DigestRules;
pub use crate::digest_text::{agent_id, diff_hits, has_blocker, is_sha, reviewer_marker};

/// The CI state of a PR head, from the GitHub status check rollup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ci {
    /// The head has no check.
    None,
    Pass,
    Pending,
    Fail,
}

impl Ci {
    pub fn word(self) -> &'static str {
        match self {
            Ci::None => "none",
            Ci::Pass => "pass",
            Ci::Pending => "pending",
            Ci::Fail => "fail",
        }
    }
}

/// One open PR, as GitHub lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pr {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub draft: bool,
    /// The full head SHA.
    pub head: String,
    /// `MERGEABLE`, `CONFLICTING` or `UNKNOWN`.
    pub mergeable: String,
    pub labels: Vec<String>,
    pub created_at: i64,
    pub body: String,
    pub files: Vec<String>,
    pub ci: Ci,
    /// Issues of the same repository that the PR closes or names.
    pub linked: Vec<u64>,
}

/// One PR comment or review: the account, the text and the link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub author: String,
    pub body: String,
    pub url: String,
    /// The review state (`APPROVED`, `CHANGES_REQUESTED`, ...); empty for
    /// a comment.
    pub state: String,
    /// The time of the note (seconds from 1970), 0 when unknown.
    pub at: i64,
}

/// The result of the word test on the diff (test 2 of the safety rule).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffCheck {
    /// Not read: the path test hit first, or the rules have no word.
    Skipped,
    Hit,
    Clean,
    /// The diff could not be read. In doubt, the PR is a safety PR.
    Failed,
}

/// One reason that a PR waits for the maintainer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    P1,
    SafetyPath,
    SafetyWord,
    /// The diff was not read, so the PR counts as a safety PR.
    SafetyUnread,
    MaintainerPath,
    Outside,
    Process,
    Label(String),
}

impl Reason {
    pub fn word(&self) -> String {
        match self {
            Reason::P1 => "P1".into(),
            Reason::SafetyPath => "safety-path".into(),
            Reason::SafetyWord => "safety-word".into(),
            Reason::SafetyUnread => "safety (diff not read)".into(),
            Reason::MaintainerPath => "maintainer-path".into(),
            Reason::Outside => "outside".into(),
            Reason::Process => "process".into(),
            Reason::Label(name) => name.clone(),
        }
    }
}

/// A counted review: the agent id and the link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counted {
    pub agent: String,
    pub url: String,
}

/// The maintainer's word for a PR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Word {
    None,
    /// A `Maintainer:` line for the current head: the PR no longer waits.
    ForHead,
    /// Only a line for an older head: the head moved, a new line is needed.
    OldHead(String),
}

/// One PR of the digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub pr: Pr,
    /// The index of the priority label in the rules (0 is highest).
    pub priority: Option<usize>,
    pub reasons: Vec<Reason>,
    pub counted: Vec<Counted>,
    pub needed: u32,
    /// Heads of clean reviews that are not the current head.
    pub old_reviews: Vec<String>,
    pub word: Word,
    /// Each condition that is not true, except the maintainer's word.
    pub missing: Vec<String>,
}

impl Entry {
    pub fn ready(&self) -> bool {
        self.missing.is_empty()
    }
}

fn has_label(pr: &Pr, name: &str) -> bool {
    pr.labels
        .iter()
        .any(|label| label.eq_ignore_ascii_case(name))
}

fn same_login(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// The best (lowest index) priority among these labels.
pub fn best_priority(labels: &[String], rules: &DigestRules) -> Option<usize> {
    rules
        .priorities
        .iter()
        .position(|p| labels.iter().any(|label| label.eq_ignore_ascii_case(p)))
}

fn path_hit(files: &[String], prefixes: &[String]) -> bool {
    files.iter().any(|file| {
        prefixes
            .iter()
            .any(|prefix| file.starts_with(prefix.as_str()))
    })
}

/// True when the path test (test 1) makes the PR a safety PR.
pub fn safety_path_hit(pr: &Pr, rules: &DigestRules) -> bool {
    path_hit(&pr.files, &rules.safety_paths)
}

/// The wait reasons of a PR. `issue_labels` has the labels of the open
/// issues. `collaborators` has the accounts with push access.
pub fn reasons(
    pr: &Pr,
    rules: &DigestRules,
    issue_labels: &HashMap<u64, Vec<String>>,
    collaborators: &[String],
    diff: DiffCheck,
) -> Vec<Reason> {
    let mut out = Vec::new();
    if let Some(p1) = &rules.p1 {
        let linked_p1 = pr.linked.iter().any(|n| {
            issue_labels
                .get(n)
                .is_some_and(|labels| labels.iter().any(|l| l.eq_ignore_ascii_case(p1)))
        });
        if has_label(pr, p1) || linked_p1 {
            out.push(Reason::P1);
        }
    }
    if safety_path_hit(pr, rules) {
        out.push(Reason::SafetyPath);
    }
    match diff {
        DiffCheck::Hit => out.push(Reason::SafetyWord),
        DiffCheck::Failed => out.push(Reason::SafetyUnread),
        DiffCheck::Skipped | DiffCheck::Clean => {}
    }
    if path_hit(&pr.files, &rules.maintainer_paths) {
        out.push(Reason::MaintainerPath);
    }
    if rules.outside_waits && !collaborators.iter().any(|c| same_login(c, &pr.author)) {
        out.push(Reason::Outside);
    }
    if let Some(marker) = &rules.process_marker {
        let at_start = pr.body.lines().any(|line| {
            line.trim_start_matches(|c: char| c.is_whitespace() || "#-*>".contains(c))
                .starts_with(marker.as_str())
        });
        if at_start {
            out.push(Reason::Process);
        }
    }
    for label in &rules.wait_labels {
        if has_label(pr, label) {
            out.push(Reason::Label(label.clone()));
        }
    }
    out
}

/// The heads that the maintainer named in `Maintainer: #<PR> · <sha> · ...` lines.
pub fn maintainer_heads(notes: &[Note], pr: u64, maintainer: &str) -> Vec<String> {
    let prefix = format!("Maintainer: #{pr} ");
    notes
        .iter()
        .filter(|note| same_login(&note.author, maintainer))
        // A posted digest holds prefilled lines: they are not his word.
        .filter(|note| !note.body.trim_start().starts_with(POST_MARKER))
        .flat_map(|note| note.body.lines())
        .filter(|line| !line.contains("<decision>") && !line.contains("<his words>"))
        .filter_map(|line| {
            let rest = line.trim().strip_prefix(prefix.as_str())?;
            let sha = rest
                .trim_start()
                .strip_prefix('·')?
                .trim()
                .split(' ')
                .next()?;
            is_sha(sha).then(|| sha.to_ascii_lowercase())
        })
        .collect()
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

/// Read the counted reviews, the maintainer's word and the ready mark.
pub fn evaluate(
    pr: Pr,
    reasons: Vec<Reason>,
    notes: &[Note],
    rules: &DigestRules,
    collaborators: &[String],
    priority: Option<usize>,
) -> Entry {
    let head = pr.head.to_ascii_lowercase();
    let author_agent = agent_id(&pr.body);
    let mut counted: Vec<Counted> = Vec::new();
    let mut old_reviews: Vec<String> = Vec::new();
    for note in notes {
        let Some(sha) = reviewer_marker(&note.body) else {
            continue;
        };
        if !collaborators.iter().any(|c| same_login(c, &note.author))
            || note.state == "CHANGES_REQUESTED"
            || has_blocker(&note.body)
        {
            continue;
        }
        let Some(agent) = agent_id(&note.body) else {
            continue;
        };
        // Without an Agent: line on the PR, a review of the author's own
        // account is read as the author's own.
        if author_agent.is_none() && same_login(&note.author, &pr.author) {
            continue;
        }
        if author_agent.as_deref() == Some(agent.as_str()) {
            continue;
        }
        if sha != head {
            if !old_reviews.contains(&sha) {
                old_reviews.push(sha);
            }
        } else if !counted.iter().any(|c| c.agent == agent) {
            counted.push(Counted {
                agent,
                url: note.url.clone(),
            });
        }
    }
    let needed = if reasons.contains(&Reason::P1) {
        rules.p1_reviews
    } else {
        rules.reviews
    };
    let heads = maintainer_heads(notes, pr.number, &rules.maintainer);
    let word = if heads.contains(&head) {
        Word::ForHead
    } else if let Some(last) = heads.last() {
        Word::OldHead(last.clone())
    } else {
        Word::None
    };
    let mut missing = Vec::new();
    if open_change_request(&pr, notes, collaborators) {
        missing.push("change request open".to_string());
    }
    if pr.draft {
        missing.push("draft".to_string());
    }
    if pr.mergeable != "MERGEABLE" {
        missing.push(pr.mergeable.to_ascii_lowercase());
    }
    if (counted.len() as u64) < u64::from(needed) {
        missing.push(format!("reviews {}/{needed}", counted.len()));
    }
    for label in &rules.block_labels {
        if has_label(&pr, label) {
            missing.push(format!("label {label}"));
        }
    }
    if matches!(pr.ci, Ci::Fail | Ci::Pending) {
        missing.push(format!("CI {}", pr.ci.word()));
    }
    Entry {
        pr,
        priority,
        reasons,
        counted,
        needed,
        old_reviews,
        word,
        missing,
    }
}

/// Ready first, then the priority (a PR without one last), then the oldest.
pub fn sort(entries: &mut [Entry]) {
    entries.sort_by_key(|e| {
        (
            !e.ready(),
            e.priority.unwrap_or(usize::MAX),
            e.pr.created_at,
            e.pr.number,
        )
    });
}

#[cfg(test)]
#[path = "digest_eval_tests.rs"]
mod tests;
