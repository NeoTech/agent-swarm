//! The text of the agent detail and of the message detail (NeoTech/agent-swarm#312): fields of the /console snapshot and of schema/message.schema.json; GitHub web URLs of issues and pull requests.
use super::{
    detail::Row, doing::issue_number, extras, feed, fleet, model::Model, pr_lease::file_pr,
    version_view, view::safe,
};
use ratatui::{
    style::{Color, Style},
    text::Line,
};
use serde_json::{Map, Value};

/// The most messages of an agent detail.
const LAST: usize = 10;

fn count(n: usize) -> String {
    match n {
        0 => "none".to_owned(),
        n => n.to_string(),
    }
}

fn leases_and_messages(model: &Model, id: &str, rows: &mut Vec<Row>) {
    let now = model.data["broker_time"].as_i64().unwrap_or(0);
    let held = fleet::held(model, id);
    rows.push(Row::text(""));
    rows.push(Row::text(format!("Leases: {}", count(held.len()))));
    for (lease, grouped) in model.grouped(&held) {
        rows.push(fleet::lease_row(model, lease, grouped, now).into());
        // Issue #388: the review heads and the check names of a PR lease.
        rows.extend(model.pr_detail(lease).into_iter().map(Row::text));
        // A linked pull request that the agent holds shows its URL at its own lease.
        // Issue #425: so does the one that a file lease names, when this lease is on an issue.
        let number = issue_number(lease["key"].as_str().unwrap_or(""));
        let own = |url: &String| {
            let is = |n: u64| url.ends_with(&format!("/pull/{n}"));
            held.iter()
                .filter(|other| !std::ptr::eq(**other, lease))
                .any(|other| {
                    let key = other["key"].as_str().unwrap_or("");
                    model.pr_number(key).is_some_and(is)
                        || file_pr(other).is_some_and(|n| number.is_some_and(|k| k != n) && is(n))
                })
        };
        let urls = model.lease_urls(lease).into_iter().filter(|url| !own(url));
        rows.extend(urls.map(Row::url));
    }
    let mut last: Vec<&Value> = model
        .messages
        .iter()
        .rev()
        .filter(|message| message["from"] == id || message["to"] == id)
        .take(LAST)
        .collect();
    last.reverse();
    rows.push(Row::text(""));
    rows.push(Row::text(format!("Last messages: {}", count(last.len()))));
    rows.extend(
        last.into_iter()
            .map(|message| feed::line(model, message).into()),
    );
}

/// All of the selected agent: the fleet lines, the version, each lease with its URL and the
/// last loaded messages from or to the agent.
pub(super) fn agent(model: &Model) -> Vec<Row> {
    let agents = model.agents();
    let Some(agent) = agents.get(model.selected) else {
        return vec![Row::text("No agent selected.")];
    };
    let mut rows: Vec<Row> = fleet::summary(model, agent, &[])
        .into_iter()
        .map(Row::from)
        .collect();
    // An old client already has a line with its version.
    if version_view::line(agent, &model.data["broker"]).is_none() {
        let version = match agent["client_version"].as_str() {
            Some(version) => format!("v{}", safe(version)),
            None => "unknown".into(),
        };
        rows.push(Row::text(format!("version: {version}")));
    }
    let id = agent["agent_id"].as_str().unwrap_or("");
    // Issue #370: the short history of the host (load, free memory, usage).
    rows.extend(super::host_view::usage_windows(&model.data, id).map(Row::text));
    rows.extend(super::host_view::history(&model.data, id).map(Row::text));
    leases_and_messages(model, id, &mut rows);
    rows
}

/// The message as pretty JSON.
fn json(message: &Value) -> Vec<Row> {
    let text = serde_json::to_string_pretty(message).unwrap_or_default();
    text.lines()
        .map(|line| {
            let color = if line.contains(':') {
                Color::Cyan
            } else {
                Color::Yellow
            };
            Line::styled(safe(line), Style::default().fg(color)).into()
        })
        .collect()
}

/// A value as text: a string without quotes, a list with commas. Control characters go.
fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => safe(text),
        Value::Array(items) => items.iter().map(plain).collect::<Vec<_>>().join(", "),
        other => safe(&other.to_string()),
    }
}

fn fields(name: &str, object: &Map<String, Value>, rows: &mut Vec<Row>) {
    rows.push(Row::text(""));
    rows.push(Row::text(format!("{name}:")));
    rows.extend(
        object
            .iter()
            .filter(|(_, value)| !value.is_null())
            .map(|(key, value)| Row::text(format!("  {}: {}", safe(key), plain(value)))),
    );
}

/// The broker sends the fields of a queue event as a JSON object in the body.
fn queue_fields(message: &Value) -> Option<Map<String, Value>> {
    if message["kind"] != "event" {
        return None;
    }
    serde_json::from_str(message["body"].as_str()?).ok()
}

/// The lines of a body. A line break stays; each other control character goes.
pub(super) fn body_lines(body: &str) -> impl Iterator<Item = String> + '_ {
    body.split('\n').map(|line| safe(&line.replace('\t', " ")))
}

fn header(model: &Model, message: &Value) -> Vec<Row> {
    let name = |key: &str| safe(&model.recipient(message[key].as_str().unwrap_or("")));
    let time = extras::local_time(message["ts"].as_str().unwrap_or(""));
    let mut rows = vec![
        Row::text(format!("seq: {}", plain(&message["seq"]))),
        Row::text(format!("time: {time}")),
        Row::text(format!("from: {}", name("from"))),
        Row::text(format!("to: {}", name("to"))),
        Row::text(format!("kind: {}", plain(&message["kind"]))),
    ];
    for key in ["reply_to", "event", "human", "notify", "authority"] {
        if !message[key].is_null() {
            rows.push(Row::text(format!("{key}: {}", plain(&message[key]))));
        }
    }
    if let Some(login) = message["operator"]["login"].as_str() {
        rows.push(Row::text(format!("operator: {}", safe(login))));
    }
    if let Some(cmd) = message["command"]["cmd"].as_str() {
        let args = plain(&message["command"]["args"]);
        rows.push(Row::text(format!("command: {} {args}", safe(cmd))));
    }
    rows
}

/// The message under the cursor: header fields, the body, the lease or queue fields and the
/// URLs. `x` gives the raw JSON.
pub(super) fn message(model: &Model) -> Vec<Row> {
    let Some(message) = model.selected_message() else {
        return vec![Row::text("No message selected.")];
    };
    if model.raw {
        return json(message);
    }
    let mut rows = header(model, message);
    match queue_fields(message) {
        Some(queue) => fields("queue", &queue, &mut rows),
        None => {
            rows.push(Row::text(""));
            rows.extend(body_lines(message["body"].as_str().unwrap_or("")).map(Row::text));
        }
    }
    if let Some(lease) = message["lease"].as_object() {
        fields("lease", lease, &mut rows);
    }
    let urls = model.message_urls(message);
    if !urls.is_empty() {
        rows.push(Row::text(""));
        rows.extend(urls.into_iter().map(Row::url));
    }
    rows
}

impl Model {
    /// The message under the cursor.
    pub(super) fn selected_message(&self) -> Option<&Value> {
        let visible = self.visible();
        let seqs: Vec<u64> = visible
            .iter()
            .map(|m| crate::message::seq_of(m).unwrap_or(0))
            .collect();
        visible.get(self.message_at(&seqs)).copied()
    }
    /// The URLs of a lease: its issue or pull request, then its linked pull request. A key and a
    /// number make the URL; no text of a message goes into it.
    pub(super) fn lease_urls(&self, lease: &Value) -> Vec<String> {
        let key = lease["key"].as_str().unwrap_or("");
        let number = issue_number(key);
        let of_key = number.and_then(|number| {
            let kind = if self.pr_number(key).is_some() {
                "pull"
            } else {
                "issues"
            };
            self.github_url(kind, number)
        });
        let of_pr = lease["pr"]
            .as_u64()
            .filter(|pr| Some(*pr) != number)
            .and_then(|pr| self.github_url("pull", pr));
        of_key.into_iter().chain(of_pr).collect()
    }
    /// The URLs of a lease message or of a queue event.
    pub(super) fn message_urls(&self, message: &Value) -> Vec<String> {
        match queue_fields(message) {
            Some(queue) => self.lease_urls(&Value::Object(queue)),
            None => self.lease_urls(&message["lease"]),
        }
    }
}
