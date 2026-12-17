//! The type-to-search To field of the send modal (NeoTech/agent-swarm#300); docs/console.md.
//! `target` is always the recipient that a send would use. The search text is only `query`.
use super::model::Model;
use crate::message;

/// The longest search text; the same limit as the screen search.
const MAX_QUERY_BYTES: usize = 256;

impl Model {
    /// The recipients that match the search text, an exact id or name first.
    pub(super) fn matches_of_query(&self) -> Vec<(String, String)> {
        let query = self.query.to_lowercase();
        let mut found: Vec<(String, String)> = self
            .targets()
            .into_iter()
            .filter(|(id, name)| {
                id.to_lowercase().contains(&query) || name.to_lowercase().contains(&query)
            })
            .collect();
        // A state filter (#508) is a match after the agents: `state:idle`, or its name `idle`.
        found.extend(
            super::group::filters_of_query(&query)
                .into_iter()
                .map(|filter| (filter.token.to_owned(), filter.name.to_owned())),
        );
        found.sort_by_key(|(id, name)| id.to_lowercase() != query && name.to_lowercase() != query);
        found
    }
    /// The name and the agent id of a recipient; a state filter shows its count.
    pub(super) fn recipient(&self, id: &str) -> String {
        if let Some(filter) = super::group::filter_of(id) {
            return self.filter_label(filter);
        }
        let name = self.display(id);
        if name == id {
            name
        } else {
            format!("{name} [{id}]")
        }
    }
    /// The first match is the recipient. With no match the text is the address, for example a group.
    fn resolve(&mut self) {
        self.target = match self.matches_of_query().into_iter().next() {
            Some((id, _)) if !self.query.is_empty() => id,
            // An erased search leaves no recipient: nothing stays that the field does not show.
            _ => self.query.clone(),
        };
    }
    pub(super) fn type_recipient(&mut self, ch: char) {
        if !ch.is_control() && self.query.len() + ch.len_utf8() <= MAX_QUERY_BYTES {
            self.query.push(ch);
            self.resolve();
        }
    }
    pub(super) fn erase_recipient(&mut self) {
        self.query.pop();
        self.resolve();
    }
    /// Up or Down: the next recipient of the matches.
    pub(super) fn pick_recipient(&mut self, down: bool) {
        let found = self.matches_of_query();
        let count = found.len();
        if count == 0 {
            return;
        }
        let at = found.iter().position(|(id, _)| *id == self.target);
        let next = match at {
            Some(at) if down => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
            None if down => 0,
            None => count - 1,
        };
        self.target.clone_from(&found[next].0);
    }
    /// The body takes one more character, up to the limit of a message.
    pub(super) fn type_body(&mut self, ch: char) {
        if !ch.is_control() && self.body.len() + ch.len_utf8() <= message::MAX_BODY_BYTES {
            self.body.push(ch);
        }
    }
}
