//! A state filter in the To field of the send modal (NeoTech/agent-swarm#508): one message for each
//! matching agent, through the one send path of the console; docs/console.md.
use super::model::{Mode, Model};
use crate::{error::CoorError, message, send::SendOptions};
use serde_json::Value;
use std::collections::VecDeque;

/// Above this count of receivers, a group send asks for a second confirmation.
pub(super) const LARGE_GROUP: usize = 10;
/// The roles of the services that the fleet hides by default: they take no work.
const SERVICE_ROLES: [&str; 3] = ["reader", "admin", "console"];

/// One state filter of the To field: the text that selects it, the name that the modal shows and
/// the rule of a member.
pub(super) struct Filter {
    pub token: &'static str,
    pub name: &'static str,
    member: fn(&Model, &Value) -> bool,
}

/// The state filters. A new filter (Working, Stalled, Gone, a role, a host) is one more row.
pub(super) static FILTERS: [Filter; 1] = [Filter {
    token: "state:idle",
    name: "Idle",
    member: Model::idle,
}];

/// The filter of a To text, for example `state:idle`.
pub(super) fn filter_of(target: &str) -> Option<&'static Filter> {
    FILTERS
        .iter()
        .find(|filter| filter.token.eq_ignore_ascii_case(target))
}

/// The filters that a search text selects: a start of the token, or the name.
pub(super) fn filters_of_query(query: &str) -> Vec<&'static Filter> {
    let query = query.to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    FILTERS
        .iter()
        .filter(|filter| filter.token.starts_with(&query) || filter.name.to_lowercase() == query)
        .collect()
}

/// A group send that the operator started: who gets the message next, and the results.
#[derive(Default)]
pub(super) struct Group {
    filter: Option<&'static Filter>,
    /// The confirmations that the send still needs: 1, or 2 above `LARGE_GROUP`.
    confirms: usize,
    /// The receivers that the operator confirmed and that did not get the message yet.
    pending: VecDeque<String>,
    /// The receiver of the send in progress and its retry key.
    current: Option<(String, String)>,
    sent: Vec<String>,
    /// The receivers that did not get the message, with the reason.
    skipped: Vec<(String, String)>,
    /// The result of the last group send, for the modal; `None` after a single send.
    pub note: Option<String>,
}

impl Model {
    /// The one rule of Idle (#508): the Doing line of the agent is `idle` (it holds no lease and no
    /// queue slot), the To field lists it, it is not gone, it is not a service and it is not this
    /// console.
    pub(super) fn idle(&self, agent: &Value) -> bool {
        let id = agent["agent_id"].as_str().unwrap_or("");
        !id.is_empty()
            && id != self.me
            && self.listed(agent)
            && super::live::state(agent) != Some("gone")
            && !SERVICE_ROLES.contains(&agent["role"].as_str().unwrap_or(""))
            && self.doing_items(id).iter().all(|item| item.value == "idle")
    }
    /// The ids that match `filter` now, in the order of the snapshot.
    pub(super) fn members(&self, filter: &Filter) -> Vec<String> {
        self.data["agents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|agent| (filter.member)(self, agent))
            .filter_map(|agent| agent["agent_id"].as_str().map(str::to_owned))
            .collect()
    }
    /// True when the agent `id` still matches `filter` now.
    fn still_member(&self, filter: &Filter, id: &str) -> bool {
        self.data["agents"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|agent| agent["agent_id"] == id && (filter.member)(self, agent))
    }
    /// The To text of a filter: `Idle: 3 agents [state:idle]`.
    pub(super) fn filter_label(&self, filter: &Filter) -> String {
        let count = self.members(filter).len();
        let noun = if count == 1 { "agent" } else { "agents" };
        format!("{}: {count} {noun} [{}]", filter.name, filter.token)
    }
    fn names(&self, ids: &[String]) -> String {
        ids.iter()
            .map(|id| self.display(id))
            .collect::<Vec<_>>()
            .join(", ")
    }
    /// True while a group send waits for a confirmation, sends or waits for its retry.
    pub(super) fn in_group(&self) -> bool {
        self.group.filter.is_some()
    }
    /// Enter on a filter: read the members now and ask for the confirmation.
    pub(super) fn start_group(&mut self, filter: &'static Filter) -> Option<SendOptions> {
        if self.in_group() {
            // A send that failed: the same receiver again with the same key, then the rest.
            return self.next_in_group();
        }
        self.mode = Mode::Compose;
        if !self.can_send {
            self.refusal = Some("Viewer access: sending is disabled.".into());
            return None;
        }
        if super::extras::has_placeholders(&self.body) {
            self.refusal = Some("Fill each <placeholder> before sending.".into());
            return None;
        }
        if let Err(reason) = message::check_body(&self.body) {
            self.refusal = Some(reason.into());
            return None;
        }
        let members = self.members(filter);
        if members.is_empty() {
            let text = format!("No agent is {}. Nothing was sent.", filter.name);
            self.refusal = Some(text.clone());
            self.warn(text);
            return None;
        }
        let count = members.len();
        let question = format!(
            "Send to {count} agents ({}): {}? Press y to confirm; any other key cancels.",
            filter.name,
            self.names(&members)
        );
        self.group = Group {
            filter: Some(filter),
            confirms: if count > LARGE_GROUP { 2 } else { 1 },
            pending: members.into(),
            ..Group::default()
        };
        self.refusal = None;
        self.mode = Mode::Confirm;
        self.ask(question.clone());
        self.group.note = Some(question);
        None
    }
    /// A key in the confirmation of a group send: `y` confirms, each other key cancels.
    pub(super) fn group_key(&mut self, confirm: bool) -> Option<SendOptions> {
        if confirm {
            return self.confirm_group();
        }
        self.cancel_group();
        None
    }
    fn confirm_group(&mut self) -> Option<SendOptions> {
        self.group.confirms = self.group.confirms.saturating_sub(1);
        if self.group.confirms > 0 {
            let question = format!(
                "{} agents is more than {LARGE_GROUP}. Press y again to send to each of them; any other key cancels.",
                self.group.pending.len()
            );
            self.ask(question.clone());
            self.group.note = Some(question);
            return None;
        }
        self.next_in_group()
    }
    fn cancel_group(&mut self) {
        self.group = Group::default();
        self.mode = Mode::Compose;
        self.say("Group send canceled. Nothing was sent.".into());
    }
    /// The next send of the group. Each receiver is checked again at its send.
    fn next_in_group(&mut self) -> Option<SendOptions> {
        let filter = self.group.filter?;
        if self.group.current.is_none() {
            while let Some(id) = self.group.pending.pop_front() {
                if !self.still_member(filter, &id) {
                    let reason = format!("not {} at send time", filter.name);
                    self.group.skipped.push((id, reason));
                    continue;
                }
                // With no retry key this receiver is skipped, and the next one is tried.
                match message::new_nonce() {
                    Ok(nonce) => {
                        self.group.current = Some((id, nonce));
                        break;
                    }
                    Err(err) => self.group.skipped.push((id, err)),
                }
            }
        }
        let Some((id, nonce)) = self.group.current.clone() else {
            self.finish_group();
            return None;
        };
        let mut options = SendOptions::new(&id, &self.body);
        options.nonce = Some(nonce);
        if let Err(err) = crate::send::check(&options) {
            self.group.current = None;
            self.group.skipped.push((id, err.to_string()));
            return self.next_in_group();
        }
        self.mode = Mode::Sending;
        self.refusal = None;
        self.nonce = None;
        self.ask(format!(
            "Sending to {}; the broker must confirm storage.",
            self.display(&id)
        ));
        Some(options)
    }
    /// The answer of the broker for the send in progress.
    pub(super) fn group_sent(&mut self, result: Result<(), CoorError>) -> Option<SendOptions> {
        match result {
            Ok(()) => {
                if let Some((id, _)) = self.group.current.take() {
                    self.group.sent.push(id);
                }
                self.next_in_group()
            }
            Err(err) => {
                // The retry key stays: a new Enter sends this message again with no duplicate.
                self.mode = Mode::Compose;
                self.nonce = self.group.current.as_ref().map(|(_, nonce)| nonce.clone());
                let who = self
                    .group
                    .current
                    .as_ref()
                    .map(|(id, _)| self.display(id))
                    .unwrap_or_default();
                let reason = format!(
                    "Not sent to {who}: {err}. A new send retries {who} with the same key, then the rest."
                );
                self.refusal = Some(reason.clone());
                self.warn(reason);
                None
            }
        }
    }
    /// The result list: who got the message and who was skipped, with the reason.
    fn finish_group(&mut self) {
        let group = std::mem::take(&mut self.group);
        let name = group.filter.map_or("", |filter| filter.name);
        let total = group.sent.len() + group.skipped.len();
        let mut note = format!(
            "Sent to {} of {total} agents ({name}): {}.",
            group.sent.len(),
            if group.sent.is_empty() {
                "none".into()
            } else {
                self.names(&group.sent)
            }
        );
        if !group.skipped.is_empty() {
            let skipped: Vec<String> = group
                .skipped
                .iter()
                .map(|(id, reason)| format!("{} ({reason})", self.display(id)))
                .collect();
            note.push_str(&format!(" Skipped: {}.", skipped.join(", ")));
        }
        self.body.clear();
        self.nonce = None;
        self.refusal = None;
        self.mode = Mode::Sent(std::time::Instant::now() + super::input::SENT_TIME);
        self.say(note.clone());
        self.group.note = Some(note);
    }
}

#[cfg(test)]
#[path = "group_tests.rs"]
mod tests;
