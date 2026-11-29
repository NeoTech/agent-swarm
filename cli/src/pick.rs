//! The deterministic Pick of `coor next`: which open issues are free, and their order; rules of NeoTech/Camcraft AGENTS.md "Issue Law" read from schema/pick-order.toml, design from NeoTech/agent-swarm#11 (Research 7/7).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::pick_issue::{Comment, Issue};
use crate::pick_rules::{ClaimRules, Lane, OrderKey, PickRules};

/// One live lease of the channel, as the lease list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseView {
    pub key: String,
    pub kind: String,
    /// The lane of a lease that the dispatcher gave.
    pub lane: Option<String>,
}

/// The options that select a part of the Pick.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    pub lane: Option<String>,
    pub effort: Option<String>,
}

/// One free issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub issue: u64,
    pub lane: String,
    pub priority: String,
}

/// The result of the Pick on one issue list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// The free issues, the first one is the next issue.
    pub candidates: Vec<Candidate>,
    /// For each lane: the issues that hold a slot on GitHub (a slot label, a
    /// live claim comment) or with a lease that has no lane. The broker
    /// counts the leases that have a lane.
    pub used: BTreeMap<String, u32>,
    /// Diagnostic lines: issues that the Pick could not sort.
    pub notes: Vec<String>,
}

/// True if a person who cannot set labels holds the issue with a claim
/// comment. The claim is live while the last comment of the claimant is
/// newer than `live_hours`. A comment with no time counts as new.
pub fn has_live_claim(rules: &ClaimRules, comments: &[Comment], now: i64) -> bool {
    let starts = |comment: &Comment, list: &[String]| list.iter().any(|prefix| comment.start.starts_with(&prefix.to_lowercase()));
    // author -> (holds a claim, the time of the last comment)
    let mut authors: BTreeMap<&str, (bool, Option<i64>)> = BTreeMap::new();
    for comment in comments {
        if rules.label_setters.iter().any(|known| known.eq_ignore_ascii_case(&comment.association)) {
            continue;
        }
        let state = authors.entry(comment.author.as_str()).or_insert((false, Some(i64::MIN)));
        if starts(comment, &rules.end_prefixes) {
            state.0 = false;
        } else if starts(comment, &rules.prefixes) {
            state.0 = true;
        }
        state.1 = match (state.1, comment.created) {
            (Some(last), Some(at)) => Some(last.max(at)),
            _ => None,
        };
    }
    let window = i64::from(rules.live_hours) * 3600;
    authors.values().any(|(claims, last)| *claims && last.is_none_or(|at| at > now.saturating_sub(window)))
}

/// The sort data of one issue in its lane.
struct Ranked<'a> {
    issue: &'a Issue,
    priority: usize,
    agent_filed: bool,
    user_bug: bool,
}

fn compare(order: &[OrderKey], a: &Ranked<'_>, b: &Ranked<'_>) -> Ordering {
    for key in order {
        let step = match key {
            OrderKey::Priority => a.priority.cmp(&b.priority),
            OrderKey::UserFiled => a.agent_filed.cmp(&b.agent_filed),
            // `true` must come first.
            OrderKey::UserBug => b.user_bug.cmp(&a.user_bug),
            OrderKey::Oldest => a.issue.created.cmp(&b.issue.created),
        };
        if step != Ordering::Equal {
            return step;
        }
    }
    a.issue.number.cmp(&b.issue.number)
}

fn issue_of_key(key: &str) -> Option<u64> {
    key.strip_prefix("issue:").and_then(|n| n.parse().ok())
}

/// Make the Pick. The same rules, issue list, lease list, filter and time
/// always give the same plan: the input order of the issues has no effect.
pub fn plan(rules: &PickRules, issues: &[Issue], leases: &[LeaseView], filter: &Filter, now: i64) -> Plan {
    let leased: BTreeSet<u64> = leases.iter().filter_map(|lease| issue_of_key(&lease.key)).collect();
    let with_lane: BTreeSet<u64> = leases.iter().filter(|l| l.lane.is_some()).filter_map(|l| issue_of_key(&l.key)).collect();
    let work_no_lane: BTreeSet<u64> =
        leases.iter().filter(|l| l.lane.is_none() && l.kind == "work").filter_map(|l| issue_of_key(&l.key)).collect();
    let effort_label = filter.effort.as_ref().map(|effort| format!("{}{effort}", rules.effort_prefix));
    let mut plan = Plan::default();
    let mut by_lane: BTreeMap<&str, Vec<Ranked<'_>>> = BTreeMap::new();
    let (mut no_lane, mut no_priority, mut two_priorities) = (0u32, 0u32, 0u32);
    for issue in issues {
        let has = |label: &String| issue.labels.contains(label);
        let Some(lane) = rules.lane_of(&issue.labels) else {
            no_lane += 1;
            continue;
        };
        let claimed = has_live_claim(&rules.claims, &issue.comments, now);
        let holds_slot = rules.slot_labels.iter().any(has) || claimed || work_no_lane.contains(&issue.number);
        if holds_slot && !with_lane.contains(&issue.number) {
            *plan.used.entry(lane.name.clone()).or_insert(0) += 1;
        }
        let wanted_lane = filter.lane.as_ref().is_none_or(|name| *name == lane.name);
        let wanted_effort = effort_label.as_ref().is_none_or(has);
        if rules.skip_labels.iter().any(has) || claimed || leased.contains(&issue.number) || !wanted_lane || !wanted_effort {
            continue;
        }
        let (priority, count) = rules.priority_of(&issue.labels);
        let Some(priority) = priority else {
            no_priority += 1;
            continue;
        };
        two_priorities += u32::from(count > 1);
        let agent_filed = has(&rules.agent_label);
        by_lane.entry(lane.name.as_str()).or_default().push(Ranked { issue, priority, agent_filed, user_bug: has(&rules.bug_label) && !agent_filed });
    }
    for name in &rules.lane_order {
        let (Some(lane), Some(mut ranked)): (Option<&Lane>, _) = (rules.lane(name), by_lane.remove(name.as_str())) else {
            continue;
        };
        ranked.sort_by(|a, b| compare(&lane.order, a, b));
        plan.candidates.extend(ranked.iter().map(|item| Candidate {
            issue: item.issue.number,
            lane: lane.name.clone(),
            priority: rules.priorities.get(item.priority).cloned().unwrap_or_default(),
        }));
    }
    let mut note = |count: u32, text: &str| {
        if count > 0 {
            plan.notes.push(format!("{count} {text}"));
        }
    };
    note(no_priority, "free issue(s) have no priority label and are not given: set the priority first");
    note(two_priorities, "free issue(s) have two priority labels and are read by the lower number: report them to the maintainer");
    note(no_lane, "issue(s) fit no lane of the Pick order file");
    plan
}

#[cfg(test)]
#[path = "pick_tests.rs"]
mod tests;
