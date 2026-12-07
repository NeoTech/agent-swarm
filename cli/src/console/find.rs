//! The view search and the live fleet filter of the console (NeoTech/agent-swarm#301); Rust `char::to_lowercase` and Ratatui styled spans, rules in docs/console.md.
use super::{
    github::Fetch,
    model::{Mode, Model},
    status,
};
use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};
use serde_json::Value;
use std::time::Instant;

/// The longest search or filter text; console.toml keeps the same limit.
pub(super) const MAX_BYTES: usize = 256;

fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// The words of a search text, without regard to case.
pub(super) fn words(query: &str) -> Vec<String> {
    query.split_whitespace().map(fold).collect()
}

/// True when each word is part of one of the texts. No word matches all.
pub(super) fn all_words(words: &[String], texts: &[String]) -> bool {
    let texts: Vec<String> = texts.iter().map(|text| fold(text)).collect();
    words
        .iter()
        .all(|word| texts.iter().any(|text| text.contains(word)))
}

/// One more typed character of a search or filter text.
pub(super) fn type_into(text: &mut String, ch: char) {
    if !ch.is_control() && text.len() + ch.len_utf8() <= MAX_BYTES {
        text.push(ch);
    }
}

/// The values of one broker item; the field names are not part of them.
fn values(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => out.push(text.clone()),
        Value::Number(number) => out.push(number.to_string()),
        Value::Array(items) => items.iter().for_each(|item| values(item, out)),
        Value::Object(fields) => fields.values().for_each(|item| values(item, out)),
        Value::Null | Value::Bool(_) => {}
    }
}

/// `line` with each match of a word reversed, from the span `first` on. Reversed text stays
/// without colour (NO_COLOR).
pub(super) fn highlight(line: Line<'static>, words: &[String], first: usize) -> Line<'static> {
    if words.is_empty() {
        return line;
    }
    let mut spans = Vec::new();
    for (index, span) in line.spans.into_iter().enumerate() {
        if index < first {
            spans.push(span);
        } else {
            mark(&span.content, span.style, words, &mut spans);
        }
    }
    Line {
        spans,
        style: line.style,
        alignment: line.alignment,
    }
}

fn mark(text: &str, style: Style, words: &[String], out: &mut Vec<Span<'static>>) {
    // The lower case text, and for each of its bytes the character of `text` that gave it.
    let chars: Vec<char> = text.chars().collect();
    let mut lower = String::new();
    let mut from = Vec::new();
    for (index, c) in chars.iter().enumerate() {
        lower.extend(c.to_lowercase());
        from.resize(lower.len(), index);
    }
    let mut hit = vec![false; chars.len()];
    for word in words.iter().filter(|word| !word.is_empty()) {
        for (at, found) in lower.match_indices(word.as_str()) {
            for &index in &from[at..at + found.len()] {
                hit[index] = true;
            }
        }
    }
    let mut start = 0;
    for end in 1..=chars.len() {
        if end == chars.len() || hit[end] != hit[start] {
            let part: String = chars[start..end].iter().collect();
            let style = if hit[start] {
                style.add_modifier(Modifier::REVERSED)
            } else {
                style
            };
            out.push(Span::styled(part, style));
            start = end;
        }
    }
}

impl Model {
    /// The view search: each word is part of a value of the item, or of the name of an agent in it.
    pub(super) fn matches(&self, value: &Value) -> bool {
        let words = words(&self.search);
        if words.is_empty() {
            return true;
        }
        let mut texts = Vec::new();
        values(value, &mut texts);
        for id in ["from", "to", "holder", "agent"] {
            if let Some(id) = value[id].as_str() {
                texts.push(self.display(id));
            }
        }
        all_words(&words, &texts)
    }
    /// What the fleet filter reads of one agent: who it is, its status and what it holds.
    pub(super) fn fleet_texts(&self, agent: &Value) -> Vec<String> {
        let id = agent["agent_id"].as_str().unwrap_or("");
        let mut texts = vec![id.to_owned(), self.display(id)];
        let status = &agent["status"];
        let preflight = &agent["preflight"];
        for value in [
            &agent["role"],
            &agent["owner"],
            &status["state"],
            &status["text"],
            &status["last_result"],
            &preflight["result"],
            &preflight["reason"],
            &preflight["level"],
        ] {
            texts.extend(value.as_str().map(str::to_owned));
        }
        texts.extend(super::host_view::text(&self.data, id));
        texts.extend(super::live::state(agent).map(str::to_owned));
        texts.extend(
            status["state"]
                .as_str()
                .and_then(status::label)
                .map(str::to_owned),
        );
        if status["stale"] == true {
            texts.push("stale".into());
        }
        let now = self.data["broker_time"].as_i64().unwrap_or(0);
        let at = Instant::now();
        for lease in self.data["leases"].as_array().into_iter().flatten() {
            let live = lease["expires_ms"].as_i64().is_some_and(|end| end > now);
            if lease["holder"] != id || !live {
                continue;
            }
            let key = lease["key"].as_str().unwrap_or("");
            texts.push(key.to_owned());
            texts.push(self.shown_key(key));
            if let Some(number) = self.pr_number(key) {
                let title = self.doing.github.get(number, at);
                texts.extend(title.map(|issue| issue.title.clone()));
            }
            if let Some(pr) = lease["pr"].as_u64() {
                texts.push(format!("pr:{pr} #{pr}"));
            }
        }
        // The Doing line has the issue and PR numbers, also of a review or merge slot of the queue.
        // `idle` with no number is not a thing that the agent holds, and `idle` is a live state.
        for item in self.doing_items(id) {
            if let Some(number) = item.number {
                texts.push(format!("{} #{number}", item.value));
            }
        }
        texts
    }
    pub(super) fn fleet_matches(&self, agent: &Value) -> bool {
        let words = words(&self.fleet_filter);
        words.is_empty() || all_words(&words, &self.fleet_texts(agent))
    }
    /// The owner line of a fleet entry. It shows only when a filter word is part of the owner,
    /// so that the match is on the screen.
    pub(super) fn owner_line(&self, agent: &Value, words: &[String]) -> Option<Line<'static>> {
        let owner = super::view::safe(agent["owner"].as_str()?);
        let lower = fold(&owner);
        words
            .iter()
            .any(|word| lower.contains(word))
            .then(|| Line::from(vec![Span::raw("owner "), Span::raw(owner)]))
    }
    /// Change the list and keep the selection on the same agent; a hidden one gives the first.
    pub(super) fn keep_selected(&mut self, change: impl FnOnce(&mut Self)) {
        let selected = self.agent().to_owned();
        change(self);
        self.selected = self
            .agents()
            .iter()
            .position(|agent| agent["agent_id"].as_str() == Some(selected.as_str()))
            .unwrap_or(0);
    }
    /// Keep one GitHub answer. A PR title can add a match above the selected agent.
    pub(super) fn github_loaded(&mut self, number: u64, fetch: Fetch, now: Instant) {
        self.keep_selected(|model| model.doing.github.loaded(number, fetch, now));
    }
    /// Leave the filter field. Enter keeps the filter and Esc clears it.
    pub(super) fn close_filter(&mut self, clear: bool) {
        if clear {
            self.keep_selected(|model| model.fleet_filter.clear());
        }
        self.mode = Mode::Browse;
    }
}
