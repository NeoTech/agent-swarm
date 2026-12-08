//! The Doing line and filter of the terminal console fleet (issue #263): the rules of worker/src/web_console_doing.ts over the /console snapshot; docs/console.md.
use super::{
    github::{Cache, Issue},
    model::Model,
};
use ratatui::{
    style::{Color, Style},
    text::{Line, Span},
};
use serde_json::Value;
use std::time::Instant;

/// The filter values of the `d` key, in the order of the web console chips.
pub(super) const FILTERS: [&str; 6] = ["all", "review", "fixup", "issue", "merge", "idle"];
/// The display order of the values. `issue?` is `issue` without GitHub data.
const ORDER: [&str; 6] = ["review", "fixup", "issue", "issue?", "merge", "idle"];
/// The labels of an open PR that mean "the author must fix it".
const FIXUP_LABELS: [&str; 2] = ["needs-rework", "conflicts"];
/// The largest safe integer of JavaScript: the web console uses the same bound.
const SAFE: u64 = 9_007_199_254_740_991;

/// The Doing state of the console: the filter and the GitHub answers.
pub(super) struct Doing {
    pub filter: usize,
    pub github: Cache,
    /// Issue #388: what blocks each pull request that the GitHub reader found.
    pub states: Cache<super::pr_state::PrState>,
}

impl Default for Doing {
    fn default() -> Self {
        Self {
            filter: 0,
            github: Cache::default(),
            states: Cache::with_ttl(super::github::STATE_TTL),
        }
    }
}

/// One Doing value. `number` is the PR or the issue that the web console links to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Item {
    pub value: &'static str,
    pub number: Option<u64>,
}

fn positive(value: &Value) -> Option<u64> {
    value.as_u64().filter(|n| (1..=SAFE).contains(n))
}
/// The number of an `issue:N` key. A leading zero or another form is not an issue lease.
pub(super) fn issue_number(key: &str) -> Option<u64> {
    let digits = key.strip_prefix("issue:")?;
    if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|n| *n <= SAFE)
}
/// A review slot or a merge lease of the queue while it is active on the broker clock.
fn active(entry: &Value, now: i64) -> bool {
    entry["state"] == "active"
        && entry["agent"].is_string()
        && positive(&entry["pr"]).is_some()
        && entry["expires_at"]
            .as_f64()
            .is_some_and(|end| end > now as f64)
}

/// The Doing items of one agent from its live leases, the queue entries and the GitHub data.
pub(super) fn items(
    agent: &str,
    leases: &[&Value],
    queue: &[Value],
    now: i64,
    github: &dyn Fn(u64) -> Option<Issue>,
) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    let mut add = |value: &'static str, number: Option<u64>| {
        let item = Item { value, number };
        if !items.contains(&item) {
            items.push(item);
        }
    };
    for entry in queue {
        if entry["agent"] == agent && active(entry, now) {
            match entry["kind"].as_str() {
                Some("review") => add("review", positive(&entry["pr"])),
                Some("merge") => add("merge", positive(&entry["pr"])),
                _ => {}
            }
        }
    }
    for lease in leases {
        let pr = positive(&lease["pr"]);
        let key = lease["key"].as_str().unwrap_or("");
        // The old review lock (docs/protocol.md, section 9) is also a review.
        if key == "review" {
            add("review", pr);
            continue;
        }
        // A file: or coordinator: lease alone is not work.
        let Some(number) = issue_number(key) else {
            continue;
        };
        match lease["kind"].as_str() {
            Some("review") => add("review", Some(pr.unwrap_or(number))),
            Some("fixup") => add("fixup", Some(pr.unwrap_or(number))),
            // A work lease: the labels of its linked PR, or of the issue when the lease names no PR.
            _ => match github(pr.unwrap_or(number)) {
                None => add("issue?", Some(number)),
                Some(data)
                    if !data.closed
                        && data
                            .labels
                            .iter()
                            .any(|label| FIXUP_LABELS.contains(&label.as_str())) =>
                {
                    add("fixup", Some(pr.unwrap_or(number)))
                }
                Some(_) => add("issue", Some(number)),
            },
        }
    }
    if items.is_empty() {
        items.push(Item {
            value: "idle",
            number: None,
        });
    }
    items.sort_by_key(|item| ORDER.iter().position(|v| *v == item.value));
    items
}

/// The numbers that the GitHub reader must read: the PR of each work lease, else its issue.
pub(super) fn numbers(leases: &[&Value]) -> Vec<u64> {
    leases
        .iter()
        .filter(|lease| !matches!(lease["kind"].as_str(), Some("review" | "fixup")))
        .filter_map(|lease| {
            let number = issue_number(lease["key"].as_str().unwrap_or(""))?;
            Some(positive(&lease["pr"]).unwrap_or(number))
        })
        .collect()
}

/// The PR numbers that a lease names or that an active queue slot holds: their blocker state is
/// read (issue #388). A review or fixup lease on `issue:N` is about the PR N.
pub(super) fn pr_numbers(leases: &[&Value], queue: &[Value], now: i64) -> Vec<u64> {
    let mut out: Vec<u64> = leases
        .iter()
        .flat_map(|lease| {
            let key = issue_number(lease["key"].as_str().unwrap_or(""));
            let review = matches!(lease["kind"].as_str(), Some("review" | "fixup"));
            positive(&lease["pr"]).or_else(|| key.filter(|_| review))
        })
        .collect();
    out.extend(
        queue
            .iter()
            .filter(|entry| active(entry, now))
            .filter_map(|entry| positive(&entry["pr"])),
    );
    out
}

/// The Doing line of the fleet: `Doing: review #12, issue? #5`. `issue?` is yellow, `idle` grey.
#[cfg(test)]
pub(super) fn line(items: &[Item]) -> Line<'static> {
    line_with(items, &|_| None)
}

/// The Doing line with the blocker state of each PR (issue #388): `review #12 [conflicts]`.
/// The number of `review`, `fixup` and `merge` is a PR; the number of `issue` is an issue.
pub(super) fn line_with(items: &[Item], state: &dyn Fn(u64) -> Option<String>) -> Line<'static> {
    let mut spans = vec![Span::raw("Doing: ")];
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            spans.push(Span::raw(", "));
        }
        let blocker = item
            .number
            .filter(|_| matches!(item.value, "review" | "fixup" | "merge"))
            .and_then(state);
        let text = match (item.number, blocker) {
            (Some(number), Some(state)) => format!("{} #{number} [{state}]", item.value),
            (Some(number), None) => format!("{} #{number}", item.value),
            _ => item.value.to_owned(),
        };
        let style = match item.value {
            "issue?" => Style::default().fg(Color::Yellow),
            "idle" => Style::default().fg(Color::DarkGray),
            _ => Style::default(),
        };
        spans.push(Span::styled(text, style));
    }
    Line::from(spans)
}

impl Model {
    fn live_leases(&self) -> Vec<&Value> {
        let now = self.data["broker_time"].as_i64().unwrap_or(0);
        self.data["leases"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|lease| lease["expires_ms"].as_i64().is_some_and(|end| end > now))
            .collect()
    }
    /// The Doing items of one agent with the GitHub answers of now.
    pub(super) fn doing_items(&self, id: &str) -> Vec<Item> {
        let leases: Vec<&Value> = self
            .live_leases()
            .into_iter()
            .filter(|lease| lease["holder"] == id)
            .collect();
        let queue = self.data["queue"]["entries"].as_array();
        let at = Instant::now();
        items(
            id,
            &leases,
            queue.map_or(&[], Vec::as_slice),
            self.data["broker_time"].as_i64().unwrap_or(0),
            &|number| self.doing.github.get(number, at).cloned(),
        )
    }
    /// The blocker state of a PR as a short text; `None` when unknown or when nothing blocks.
    pub(super) fn pr_blocker(&self, number: u64) -> Option<String> {
        self.doing
            .states
            .get(number, Instant::now())
            .and_then(|state| state.label())
    }
    /// The Doing line of one agent, with the blocker state of its PRs.
    pub(super) fn doing_line(&self, id: &str) -> Line<'static> {
        line_with(&self.doing_items(id), &|number| self.pr_blocker(number))
    }
    /// The Doing filter of the fleet. The `issue` filter also shows `issue?`.
    pub(super) fn doing_shown(&self, agent: &Value) -> bool {
        self.doing.filter == 0
            || self
                .doing_items(agent["agent_id"].as_str().unwrap_or(""))
                .iter()
                .any(|item| item.value.trim_end_matches('?') == FILTERS[self.doing.filter])
    }
    /// The next Doing filter.
    pub(super) fn next_doing_filter(&mut self) {
        self.doing.filter = (self.doing.filter + 1) % FILTERS.len();
        self.selected = 0;
    }
    /// The numbers to read from GitHub now; the console sends them to its reader thread.
    pub(super) fn github_wanted(&mut self, now: Instant) -> Vec<u64> {
        let leases = self.live_leases();
        // Issue #293: also each issue number, so that a lease on a PR shows as pr:N.
        let mut numbers = numbers(&leases);
        numbers.extend(super::pr_lease::lease_numbers(&leases));
        let at = self.data["broker_time"].as_i64().unwrap_or(0);
        let queue = self.data["queue"]["entries"].as_array();
        numbers.extend(pr_numbers(&leases, queue.map_or(&[], Vec::as_slice), at));
        self.doing.github.wanted(&numbers, now)
    }
}

#[cfg(test)]
#[path = "doing_tests.rs"]
mod tests;
