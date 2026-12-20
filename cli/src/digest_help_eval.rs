//! Help-wanted classification and rendering for `coor digest --help-wanted` (NeoTech/agent-swarm#529): first review, review audit, and idle takeover rules from crate::digest_rules and NeoTech/Camcraft docs/process/review.md and docs/process/merge.md.

use std::collections::HashMap;

use crate::digest_eval::{
    best_priority, collect_reviews, has_label, maintainer_word, open_change_request, same_login,
    Counted, Note, Pr, Word,
};
use crate::digest_rules::DigestRules;
use crate::digest_text::{agent_id, audit_marker, has_blocker, reviewer_marker};
use crate::error::{one_line, CoorError};

/// What kind of help an open PR needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HelpKind {
    Audit,
    Review,
    Takeover,
}

impl HelpKind {
    pub fn word(self) -> &'static str {
        match self {
            HelpKind::Audit => "audit",
            HelpKind::Review => "review",
            HelpKind::Takeover => "takeover",
        }
    }

    pub fn rank(self) -> u8 {
        match self {
            HelpKind::Audit => 0,
            HelpKind::Review => 1,
            HelpKind::Takeover => 2,
        }
    }

    pub fn parse_list(text: &str) -> Result<Vec<HelpKind>, CoorError> {
        let mut out = Vec::new();
        for part in text.split(',') {
            let kind = match part.trim().to_ascii_lowercase().as_str() {
                "review" => HelpKind::Review,
                "audit" => HelpKind::Audit,
                "takeover" => HelpKind::Takeover,
                other => {
                    return Err(CoorError::Usage(format!(
                        "unknown --kind '{}'; expected review, audit or takeover",
                        one_line(other)
                    )))
                }
            };
            if !out.contains(&kind) {
                out.push(kind);
            }
        }
        Ok(out)
    }
}

/// Identity of the agent asking for help-wanted PRs, to exclude its own work.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallerIdentity {
    pub agent: Option<String>,
    pub account: Option<String>,
}

/// Filter options for `coor digest --help-wanted`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WantedFilter {
    pub kinds: Vec<HelpKind>,
    pub idle_min_hours: Option<u32>,
    pub idle_max_hours: Option<u32>,
}

impl WantedFilter {
    pub fn includes(&self, kind: HelpKind) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&kind)
    }

    pub fn idle_bounds(&self, rules: &DigestRules) -> Result<(u32, Option<u32>), CoorError> {
        let min = self
            .idle_min_hours
            .unwrap_or_else(|| rules.takeover_idle_min_hours.unwrap_or(1));
        let max = self.idle_max_hours.or(rules.takeover_idle_max_hours);
        if let Some(m) = max {
            if min > m {
                return Err(CoorError::Usage(format!(
                    "--idle-min ({min}) cannot be greater than --idle-max ({m})"
                )));
            }
        }
        Ok((min, max))
    }
}

/// One PR classified as needing help.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantedEntry {
    pub pr: Pr,
    pub kind: HelpKind,
    pub priority: Option<usize>,
    pub counted: Vec<Counted>,
    pub needed: u32,
    pub idle_secs: i64,
    pub reason: String,
}

fn has_any_label(pr: &Pr, labels: &[String]) -> bool {
    labels.iter().any(|l| has_label(pr, l))
}

fn is_own_pr(pr: &Pr, caller: &CallerIdentity) -> bool {
    let author_agent = agent_id(&pr.body);
    if let Some(agent) = caller.agent.as_deref() {
        if author_agent.as_deref() == Some(agent) {
            return true;
        }
        if author_agent.is_none() {
            return caller
                .account
                .as_deref()
                .is_some_and(|login| same_login(&pr.author, login));
        }
        return false;
    }
    caller
        .account
        .as_deref()
        .is_some_and(|login| same_login(&pr.author, login))
}

/// True when the PR must be skipped before reading comments or reviews.
pub fn pre_skip(pr: &Pr, rules: &DigestRules, caller: &CallerIdentity) -> bool {
    pr.draft
        || has_any_label(pr, &rules.skip_labels)
        || has_any_label(pr, &rules.wait_labels)
        || is_own_pr(pr, caller)
}

fn last_author_activity(pr: &Pr, notes: &[Note]) -> i64 {
    let author_agent = agent_id(&pr.body);
    let author_note = notes
        .iter()
        .filter(|note| {
            let note_agent = agent_id(&note.body);
            if let Some(a) = author_agent.as_deref() {
                if let Some(na) = note_agent.as_deref() {
                    return na == a;
                }
                return same_login(&note.author, &pr.author)
                    && reviewer_marker(&note.body).is_none()
                    && audit_marker(&note.body).is_none();
            }
            same_login(&note.author, &pr.author)
                && reviewer_marker(&note.body).is_none()
                && audit_marker(&note.body).is_none()
        })
        .map(|note| note.at)
        .max();
    let base = match (pr.last_commit_at, author_note) {
        (Some(c), Some(n)) => c.max(n),
        (Some(c), None) => c,
        (None, Some(n)) => {
            let fallback = if pr.updated_at > 0 {
                pr.updated_at
            } else {
                pr.created_at
            };
            fallback.max(n)
        }
        (None, None) => {
            if pr.updated_at > 0 {
                pr.updated_at
            } else {
                pr.created_at
            }
        }
    };
    base.max(0)
}

fn current_head_blocker(notes: &[Note], collaborators: &[String], head: &str) -> bool {
    notes.iter().any(|note| {
        reviewer_marker(&note.body).as_deref() == Some(head)
            && collaborators.iter().any(|c| same_login(c, &note.author))
            && has_blocker(&note.body)
    })
}

fn has_valid_audit(
    pr: &Pr,
    notes: &[Note],
    collaborators: &[String],
    head: &str,
    counted: &[Counted],
) -> bool {
    let author_agent = agent_id(&pr.body);
    let counted_accounts: Vec<&str> = notes
        .iter()
        .filter(|n| {
            reviewer_marker(&n.body).as_deref() == Some(head)
                && n.state != "CHANGES_REQUESTED"
                && !has_blocker(&n.body)
        })
        .map(|n| n.author.as_str())
        .collect();
    notes.iter().any(|note| {
        if audit_marker(&note.body).as_deref() != Some(head) {
            return false;
        }
        if !collaborators.iter().any(|c| same_login(c, &note.author)) {
            return false;
        }
        if let Some(auditor) = agent_id(&note.body) {
            author_agent.as_deref() != Some(auditor.as_str())
                && !counted.iter().any(|c| c.agent == auditor)
        } else {
            author_agent.is_none()
                && !same_login(&note.author, &pr.author)
                && !counted_accounts
                    .iter()
                    .any(|acc| same_login(acc, &note.author))
        }
    })
}

fn caller_in_counted(caller: &CallerIdentity, counted: &[Counted]) -> bool {
    caller
        .agent
        .as_deref()
        .is_some_and(|me| counted.iter().any(|c| c.agent == me))
}

fn is_p1_pr(pr: &Pr, rules: &DigestRules, issue_labels: &HashMap<u64, Vec<String>>) -> bool {
    let Some(p1) = rules.p1.as_deref() else {
        return false;
    };
    has_label(pr, p1)
        || pr.linked.iter().any(|n| {
            issue_labels
                .get(n)
                .is_some_and(|labels| labels.iter().any(|l| l.eq_ignore_ascii_case(p1)))
        })
}

/// Evaluate one open PR against help-wanted review, audit, and takeover rules.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_candidate(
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
    if pre_skip(&pr, rules, caller) {
        return Ok(None);
    }
    let head = pr.head.to_ascii_lowercase();
    if maintainer_word(notes, pr.number, &head, rules) == Word::Merge {
        return Ok(None);
    }
    let mut labels = pr.labels.clone();
    if best_priority(&labels, rules).is_none() {
        for n in &pr.linked {
            labels.extend(issue_labels.get(n).cloned().unwrap_or_default());
        }
    }
    let priority = best_priority(&labels, rules);
    let p1 = is_p1_pr(&pr, rules, issue_labels);
    let needed = if p1 { rules.p1_reviews } else { rules.reviews };
    let (counted, _) = collect_reviews(&pr, notes, collaborators);
    let idle_secs = now.saturating_sub(last_author_activity(&pr, notes));
    let (min_h, max_h) = filter.idle_bounds(rules)?;

    let block_hit = rules
        .block_labels
        .iter()
        .find(|l| has_label(&pr, l))
        .cloned();
    let conflicting = pr.mergeable.eq_ignore_ascii_case("CONFLICTING");
    if conflicting || block_hit.is_some() {
        if !filter.includes(HelpKind::Takeover) || pr.head_ref_name.starts_with("release/") {
            return Ok(None);
        }
        let min_secs = i64::from(min_h) * 3600;
        let in_max = max_h.is_none_or(|m| idle_secs <= i64::from(m) * 3600);
        if idle_secs < min_secs || !in_max {
            return Ok(None);
        }
        let cause = match (conflicting, block_hit) {
            (true, Some(l)) => format!("CONFLICTING, label {l}"),
            (true, None) => "CONFLICTING".to_string(),
            (false, Some(l)) => format!("label {l}"),
            (false, None) => String::new(),
        };
        let hours = idle_secs / 3600;
        return Ok(Some(WantedEntry {
            pr,
            kind: HelpKind::Takeover,
            priority,
            counted,
            needed,
            idle_secs,
            reason: format!("{cause}, idle {hours}h"),
        }));
    }

    if open_change_request(&pr, notes, collaborators)
        || current_head_blocker(notes, collaborators, &head)
    {
        return Ok(None);
    }

    if (counted.len() as u32) < needed {
        if !filter.includes(HelpKind::Review) || caller_in_counted(caller, &counted) {
            return Ok(None);
        }
        let have = counted.len();
        return Ok(Some(WantedEntry {
            pr,
            kind: HelpKind::Review,
            priority,
            counted,
            needed,
            idle_secs,
            reason: format!("reviews {have}/{needed} at current head"),
        }));
    }

    if !filter.includes(HelpKind::Audit)
        || (p1 && counted.len() >= 2)
        || (rules.audit_safety_only && !is_safety)
        || has_valid_audit(&pr, notes, collaborators, &head, &counted)
        || caller_in_counted(caller, &counted)
    {
        return Ok(None);
    }
    let reviewer = counted
        .first()
        .map(|c| c.agent.as_str())
        .unwrap_or("unknown");
    Ok(Some(WantedEntry {
        pr,
        kind: HelpKind::Audit,
        priority,
        counted: counted.clone(),
        needed,
        idle_secs,
        reason: format!("counted review by {reviewer} without audit at current head"),
    }))
}

/// Priority first (`P1`..`P8`, unprioritized last), then kind (`audit`, `review`, `takeover`), then oldest.
pub fn sort_wanted(entries: &mut [WantedEntry]) {
    entries.sort_by_key(|e| {
        (
            e.priority.unwrap_or(usize::MAX),
            e.kind.rank(),
            e.pr.created_at,
            e.pr.number,
        )
    });
}
