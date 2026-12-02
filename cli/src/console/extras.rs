//! Console formatting and saved filters from docs/console.md, Jiff and Serde public APIs.
use super::model::{Model, ROLES};
use crate::error::CoorError;
use jiff::{tz::TimeZone, Timestamp};
use ratatui::style::Color;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

pub(super) const TEMPLATES: [&str; 4] = [
    "FYI: maintenance on <host> at <time>; jobs there may stop.",
    "Heads-up: main is red (#<N>); merges wait for the fix.",
    "Please release issue:<N> if your job has ended.",
    "Hello from <name>: watching the board.",
];
pub(super) fn has_placeholders(body: &str) -> bool {
    body.split('<').skip(1).any(|part| part.contains('>'))
}
pub(super) fn local_time(text: &str) -> String {
    text.parse::<Timestamp>()
        .map(|date| {
            date.to_zoned(TimeZone::system())
                .strftime("%Y-%m-%d %H:%M:%S %:z")
                .to_string()
        })
        .unwrap_or_else(|_| "unknown".into())
}
pub(super) fn short_time(text: &str) -> String {
    text.parse::<Timestamp>()
        .map(|date| {
            date.to_zoned(TimeZone::system())
                .strftime("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|_| "unknown".into())
}
pub(super) fn seen(text: &str, now: i64) -> String {
    let age = text
        .parse::<Timestamp>()
        .ok()
        .map(|date| {
            format!(
                "{} min ago",
                now.saturating_sub(date.as_millisecond()).max(0) / 60_000
            )
        })
        .unwrap_or_else(|| "unknown".into());
    format!("{} ({age})", local_time(text))
}
pub(super) fn lease_color(lease: &Value, now: i64) -> Color {
    let thresholds: Value =
        serde_json::from_str(include_str!("../../../worker/src/lease_age.json"))
            .unwrap_or(Value::Null);
    let kind = lease["kind"].as_str().unwrap_or("short");
    let limits = thresholds.get(kind).unwrap_or(&thresholds["short"]);
    let amber = limits[0].as_f64().unwrap_or(1.5) * 3_600_000.0;
    let red = limits[1].as_f64().unwrap_or(3.0) * 3_600_000.0;
    let age = now.saturating_sub(lease["taken_ms"].as_i64().unwrap_or(now)) as f64;
    if age >= red {
        Color::Red
    } else if age >= amber {
        Color::Yellow
    } else {
        Color::Reset
    }
}
pub(super) fn lease_text(lease: &Value, now: i64) -> String {
    let age = now
        .saturating_sub(lease["taken_ms"].as_i64().unwrap_or(now))
        .max(0)
        / 60_000;
    format!("{} | {age} min", lease["key"].as_str().unwrap_or("unknown"))
}
pub(super) fn help_text() -> String {
    let roles: Vec<String> = serde_json::from_str(include_str!(
        "../../../worker/src/console_help.json"
    ))
    .unwrap_or_else(|_| vec!["Role help is unavailable: invalid embedded help text.".into()]);
    format!("Keys\nUp/Down select agent | s services | v view | R show or hide retired agents\nSpace agent filter | r role | f kind | / search | c clear\nPgUp/PgDn select older/newer message | Enter JSON | Esc close\nm send | b broadcast | To: Up/Down picker | Tab field | F2 template\nEnter send | y confirm broadcast | ? help | q quit\nAudit view (v): f operation | t since | Space agent | / search | u reload\n\n{}", roles.join("\n"))
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Filters {
    search: String,
    agent: String,
    role: usize,
    services: bool,
    kind: usize,
}
impl Model {
    pub fn matches(&self, value: &Value) -> bool {
        let mut text = value.to_string();
        for id in ["agent_id", "from", "to", "holder", "agent"] {
            text.push_str(&self.display(value[id].as_str().unwrap_or("")));
        }
        if let Some(id) = value["agent_id"].as_str() {
            for lease in self.data["leases"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|l| l["holder"] == id)
            {
                text.push_str(&lease.to_string());
            }
        }
        self.search.is_empty() || text.to_lowercase().contains(&self.search.to_lowercase())
    }

    pub fn targets(&self) -> Vec<(String, String)> {
        let mut targets = vec![("all".into(), "all".into())];
        // Issue #162: a retired agent is not a target until R shows retired agents.
        let agents = self.data["agents"].as_array().into_iter().flatten();
        for agent in agents.filter(|a| self.show_retired || a["token_state"] != "ended") {
            if let Some(id) = agent["agent_id"].as_str() {
                targets.push((id.into(), self.display(id)));
            }
        }
        targets
    }
    pub fn restore_filters(&mut self, home: &Path) -> Result<(), CoorError> {
        let text = match std::fs::read_to_string(home.join("console.toml")) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(CoorError::Io("cannot read console filters".into())),
        };
        let filters: Filters = toml::from_str(&text)
            .map_err(|_| CoorError::Config("invalid console filters".into()))?;
        if filters.search.len() > 256
            || filters.role >= ROLES.len()
            || filters.kind > 3
            || (!filters.agent.is_empty() && !crate::message::is_agent_id(&filters.agent))
        {
            return Err(CoorError::Config("invalid console filters".into()));
        }
        self.search = filters.search;
        self.role = filters.role;
        self.kind = filters.kind;
        self.show_services = filters.services;
        // Resolve against the unfiltered snapshot, then use an independent ID for the filter.
        self.agent_filter = filters.agent;
        self.filter_agent = !self.agent_filter.is_empty();
        Ok(())
    }
    pub fn save_filters(&self, home: &Path) -> Result<(), CoorError> {
        // A search text with a token form is not kept on disk: the file is not private (#154).
        let search = if crate::message::contains_token(&self.search) {
            ""
        } else {
            self.search.as_str()
        };
        let filters = serde_json::json!({"search":search,"agent":if self.filter_agent { self.agent_filter.as_str() } else { "" },"role":self.role,"services":self.show_services,"kind":self.kind});
        let text = format!(
            "search = {}\nagent = {}\nrole = {}\nservices = {}\nkind = {}\n",
            filters["search"],
            filters["agent"],
            filters["role"],
            filters["services"],
            filters["kind"]
        );
        std::fs::write(home.join("console.toml"), text)
            .map_err(|_| CoorError::Io("cannot save console filters".into()))
    }
}
