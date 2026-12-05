//! The Outdated filter and the sort of the fleet (issue #314): the rules of worker/src/web_console_view.ts and web_console_versions.ts; docs/console.md.
use super::{model::Model, version_view};
use jiff::Timestamp;
use serde_json::Value;
use std::cmp::Reverse;

/// The orders of the `S` key. The first is the order of the broker.
pub(super) const SORTS: [&str; 4] = ["broker", "name", "last seen", "Doing"];
/// The Doing order; `issue?` counts as `issue`.
const DOING: [&str; 5] = ["review", "fixup", "issue", "merge", "idle"];

impl Model {
    /// False when the Outdated filter is on and the client of the agent has no update mark.
    pub(super) fn version_shown(&self, agent: &Value) -> bool {
        !self.outdated || version_view::line(agent, &self.data["broker"]).is_some()
    }

    /// Put the agents in the order of `S`. The agent id decides between equal agents.
    pub(super) fn sort_agents(&self, agents: &mut [&Value]) {
        let id = |agent: &Value| agent["agent_id"].as_str().unwrap_or("").to_owned();
        let name = |agent: &Value| (self.display(&id(agent)).to_lowercase(), id(agent));
        match SORTS.get(self.sort) {
            Some(&"name") => agents.sort_by_cached_key(|agent| name(agent)),
            // The newest first; an agent with no time is last.
            Some(&"last seen") => agents.sort_by_cached_key(|agent| {
                let seen = agent["last_seen"]
                    .as_str()
                    .and_then(|text| text.parse::<Timestamp>().ok());
                (Reverse(seen), id(agent))
            }),
            Some(&"Doing") => agents.sort_by_cached_key(|agent| {
                let first = self.doing_items(&id(agent)).into_iter().next();
                let (rank, number) = first.map_or((DOING.len(), None), |item| {
                    let value = item.value.trim_end_matches('?');
                    let rank = DOING.iter().position(|v| *v == value);
                    (rank.unwrap_or(DOING.len()), item.number)
                });
                (rank, number, name(agent))
            }),
            _ => {}
        }
    }

    /// `o`
    pub(super) fn toggle_outdated(&mut self) {
        self.keep_selected(|model| model.outdated = !model.outdated);
    }

    /// `S`
    pub(super) fn next_sort(&mut self) {
        self.keep_selected(|model| model.sort = (model.sort + 1) % SORTS.len());
        self.say(format!("Fleet order: {}.", SORTS[self.sort]));
    }
}
