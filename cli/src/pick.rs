//! The deterministic Pick of `coor next`: which open issues are free, and their order; rules of NeoTech/Camcraft AGENTS.md "Issue Law" read from schema/pick-order.toml, design from NeoTech/agent-swarm#11 (Research 7/7).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::claim::{claim_state, ClaimState, Sign, Signs};
use crate::pick_issue::Issue;
use crate::pick_rules::{OrderKey, PickRules, DEFAULT_LAST};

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
    /// The free issues, the first one is the next issue. With more than one
    /// lane, the lanes are merged by the priority of their first issues.
    pub candidates: Vec<Candidate>,
    /// For each lane: the issues that hold a slot on GitHub (a slot label, a
    /// live claim comment) or with a lease that has no lane. The broker
    /// counts the leases that have a lane.
    pub used: BTreeMap<String, u32>,
    /// Diagnostic lines: issues that the Pick could not sort.
    pub notes: Vec<String>,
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

/// Merge the sorted lanes into one list. Each step takes the first issue of
/// the lane whose first issue has the better priority; at the same priority
/// the lane that is first in `lane_order` gives its issue. The order inside
/// a lane does not change. The broker skips a candidate whose lane is full,
/// so the caller gets the best issue of the lanes that have a free slot.
fn merge_lanes<'a>(
    rules: &PickRules,
    mut by_lane: BTreeMap<&str, Vec<Ranked<'a>>>,
) -> Vec<(&'a Issue, usize, String)> {
    let mut queues: Vec<(&String, std::collections::VecDeque<Ranked<'a>>)> = Vec::new();
    for name in &rules.lane_order {
        if let (Some(lane), Some(mut ranked)) = (rules.lane(name), by_lane.remove(name.as_str())) {
            ranked.sort_by(|a, b| compare(&lane.order, a, b));
            queues.push((&lane.name, ranked.into()));
        }
    }
    let mut merged = Vec::new();
    loop {
        // `min_by_key` gives the first of equal lanes: the order of `lane_order`.
        let best = queues
            .iter_mut()
            .filter(|(_, queue)| !queue.is_empty())
            .min_by_key(|(_, queue)| queue.front().map(|item| item.priority));
        let Some((name, queue)) = best else {
            return merged;
        };
        if let Some(item) = queue.pop_front() {
            merged.push((item.issue, item.priority, (*name).clone()));
        }
    }
}

/// Make the Pick. The same rules, issue list, lease list, signs, filter and
/// time always give the same plan: the input order of the issues has no
/// effect. `signs` decides the claims whose comments are older than the live
/// window (`claim_signs::gather`); a claim with no sign is held as live.
pub fn plan(
    rules: &PickRules,
    issues: &[Issue],
    leases: &[LeaseView],
    signs: &Signs,
    filter: &Filter,
    now: i64,
) -> Plan {
    let leased: BTreeSet<u64> = leases
        .iter()
        .filter_map(|lease| issue_of_key(&lease.key))
        .collect();
    let with_lane: BTreeSet<u64> = leases
        .iter()
        .filter(|l| l.lane.is_some())
        .filter_map(|l| issue_of_key(&l.key))
        .collect();
    let work_no_lane: BTreeSet<u64> = leases
        .iter()
        .filter(|l| l.lane.is_none() && l.kind == "work")
        .filter_map(|l| issue_of_key(&l.key))
        .collect();
    let effort_label = filter
        .effort
        .as_ref()
        .map(|effort| format!("{}{effort}", rules.effort_prefix));
    let mut plan = Plan::default();
    let mut by_lane: BTreeMap<&str, Vec<Ranked<'_>>> = BTreeMap::new();
    let (mut no_lane, mut no_priority, mut two_priorities, mut no_sign) = (0u32, 0u32, 0u32, 0u32);
    let mut defaulted = 0u32;
    for issue in issues {
        let has = |label: &String| issue.labels.contains(label);
        let Some(lane) = rules.lane_of(&issue.labels) else {
            no_lane += 1;
            continue;
        };
        let skipped = rules.skip_labels.iter().any(has);
        // (a contributor holds the issue, the claim holds a lane slot)
        let (claimed, claim_slot) = match claim_state(&rules.claims, &issue.comments, now) {
            ClaimState::Free => (false, false),
            ClaimState::Live => (true, true),
            // The label of a skipped issue is the record of its state.
            ClaimState::Old(_) if skipped => (false, false),
            ClaimState::Old(_) => match signs.get(&issue.number) {
                // "From the claim until its PR is open": an open PR holds the issue and no slot.
                Some(Sign::OpenPr) => (true, false),
                Some(Sign::Branch) => (true, true),
                Some(Sign::Stale) => (false, false),
                None => {
                    no_sign += 1;
                    (true, false)
                }
            },
        };
        let holds_slot =
            rules.slot_labels.iter().any(has) || claim_slot || work_no_lane.contains(&issue.number);
        if holds_slot && !with_lane.contains(&issue.number) {
            *plan.used.entry(lane.name.clone()).or_insert(0) += 1;
        }
        let wanted_lane = filter.lane.as_ref().is_none_or(|name| *name == lane.name);
        let wanted_effort = effort_label.as_ref().is_none_or(has);
        if skipped || claimed || leased.contains(&issue.number) || !wanted_lane || !wanted_effort {
            continue;
        }
        let (priority, count) = rules.priority_of(&issue.labels);
        let priority = match (priority, rules.default_rank()) {
            (Some(priority), _) => priority,
            (None, Some((rank, _))) => {
                defaulted += 1;
                rank
            }
            (None, None) => {
                no_priority += 1;
                continue;
            }
        };
        two_priorities += u32::from(count > 1);
        let agent_filed = has(&rules.agent_label);
        by_lane.entry(lane.name.as_str()).or_default().push(Ranked {
            issue,
            priority,
            agent_filed,
            user_bug: has(&rules.bug_label) && !agent_filed,
        });
    }
    plan.candidates = merge_lanes(rules, by_lane)
        .into_iter()
        .map(|(issue, priority, lane)| Candidate {
            issue: issue.number,
            lane,
            // The rank after the last label is the default "last" (#534).
            priority: rules
                .priorities
                .get(priority)
                .map_or(DEFAULT_LAST, String::as_str)
                .to_string(),
        })
        .collect();
    let default_note = format!(
        "free issue(s) have no priority label and got the default priority '{}'",
        rules.default_rank().map_or("", |(_, text)| text)
    );
    let mut note = |count: u32, text: &str| {
        if count > 0 {
            plan.notes.push(format!("{count} {text}"));
        }
    };
    note(
        no_priority,
        "free issue(s) have no priority label and are not given: set the priority first",
    );
    note(defaulted, &default_note);
    note(two_priorities, "free issue(s) have two priority labels and are read by the lower number: report them to the maintainer");
    note(no_sign, "issue(s) have a claim comment older than the live window, and their pull requests and branches were not read: they are held and not given");
    note(no_lane, "issue(s) fit no lane of the Pick order file");
    plan
}

#[cfg(test)]
#[path = "pick_tests.rs"]
mod tests;
