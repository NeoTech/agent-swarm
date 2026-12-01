//! Console Audit view: reads the channel audit route of docs/protocol.md (section 15), NeoTech/agent-swarm#163.
use super::{extras, model::Model, view::safe};
use crate::credentials::Token;
use crate::error::{one_line, CoorError};
use crossterm::event::KeyCode;
use ratatui::text::Line;
use serde_json::Value;
use std::time::{Duration, Instant};

/// The index of the Audit view in the `v` cycle of the console panels.
pub(super) const PANEL: usize = 4;
/// The `t` cycle; `all` sends no `since` and takes the 30 days of the broker.
pub(super) const SINCE: [&str; 4] = ["all", "1h", "24h", "7d"];
/// The poll cadence of the console feed (docs/console.md, "Cost and limits").
const POLL: Duration = Duration::from_secs(30);
/// The shortest time between two audit requests, so fast filter keys do not hammer the broker.
const GAP: Duration = Duration::from_secs(1);
const UNAVAILABLE: &str = "Audit not available for this login.";

/// One audit line, already one line of text and scrubbed of the console token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Row {
    pub when: String,
    pub what: String,
    pub who: String,
    pub target: String,
    pub why: String,
}

/// One answer of the audit route: its rows and the `more` flag of the broker.
#[derive(Debug, Default)]
pub(super) struct Page {
    pub rows: Vec<Row>,
    pub more: bool,
}
impl From<Vec<Row>> for Page {
    fn from(rows: Vec<Row>) -> Self {
        Self { rows, more: false }
    }
}

#[derive(Default)]
pub(super) struct Audit {
    pub rows: Vec<Row>,
    /// 0 is all operations; 1.. is `crate::audit::OPERATIONS[op - 1]`.
    pub op: usize,
    pub since: usize,
    /// A message instead of rows: unavailable, loading or a failure.
    pub note: Option<String>,
    /// The broker left out matching lines (`more: true`).
    pub more: bool,
    unavailable: bool,
    dirty: bool,
    in_flight: bool,
    shown: bool,
    last: Option<Instant>,
    route: String,
}

impl Audit {
    pub fn op_name(&self) -> &'static str {
        self.op
            .checked_sub(1)
            .and_then(|i| crate::audit::OPERATIONS.get(i).copied())
            .unwrap_or("all")
    }
    pub fn since_name(&self) -> &'static str {
        SINCE.get(self.since).copied().unwrap_or("all")
    }
    /// The answer of one request. 401, 403 and 404 stop the view: this login cannot read audit lines.
    pub fn loaded(&mut self, result: Result<Page, CoorError>) {
        self.in_flight = false;
        match result {
            Ok(page) => {
                self.note = page
                    .rows
                    .is_empty()
                    .then(|| "No audit line matches.".into());
                self.rows = page.rows;
                self.more = page.more;
            }
            Err(CoorError::Refused {
                status: 401 | 403 | 404,
                ..
            }) => {
                self.unavailable = true;
                self.more = false;
                self.rows.clear();
                self.note = Some(UNAVAILABLE.into());
            }
            Err(err) => {
                self.note = Some(format!(
                    "Audit unavailable: {}. The view is stale.",
                    one_line(&err.to_string())
                ));
            }
        }
    }
}

/// The route tail for the filters. Each value is fixed text or an agent id that the console checked.
fn route(op: &str, since: &str, agent: Option<&str>) -> String {
    let mut query = Vec::new();
    if since != "all" {
        query.push(format!("since={since}"));
    }
    if let Some(agent) = agent.filter(|a| crate::message::is_agent_id(a)) {
        query.push(format!("agent={agent}"));
    }
    if op != "all" {
        query.push(format!("op={op}"));
    }
    if query.is_empty() {
        "audit".into()
    } else {
        format!("audit?{}", query.join("&"))
    }
}

/// The rows of one answer. Each field is one line and has no copy of the console token.
/// The scrub comes before the truncation of `one_line`: a token across the cut leaves no part.
pub(super) fn rows(answer: &Value, token: &Token) -> Result<Page, CoorError> {
    let invalid = || CoorError::Protocol("invalid audit answer".into());
    let text = |entry: &Value, key: &str| one_line(&token.scrub(entry[key].as_str().unwrap_or("")));
    let rows = answer["entries"]
        .as_array()
        .ok_or_else(invalid)?
        .iter()
        .map(|entry| {
            if !entry.is_object() {
                return Err(invalid());
            }
            Ok(Row {
                when: text(entry, "when"),
                what: text(entry, "what"),
                who: text(entry, "who"),
                target: text(entry, "target"),
                why: text(entry, "why"),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Page {
        rows,
        more: answer["more"].as_bool() == Some(true),
    })
}

impl Model {
    fn audit_agent(&self) -> Option<&str> {
        if !self.filter_agent {
            None
        } else if self.agent_filter.is_empty() {
            Some(self.agent())
        } else {
            Some(&self.agent_filter)
        }
    }
    /// The route to fetch now, if any: on entry to the view, after a filter change and each 30 s.
    pub fn audit_due(&mut self, now: Instant) -> Option<String> {
        let route = route(
            self.audit.op_name(),
            self.audit.since_name(),
            self.audit_agent(),
        );
        let audit = &mut self.audit;
        if self.panel != PANEL {
            audit.shown = false;
            return None;
        }
        if audit.unavailable || audit.in_flight {
            return None;
        }
        let since_last = audit.last.map(|last| now.saturating_duration_since(last));
        let changed = audit.dirty || !audit.shown || route != audit.route;
        let due = match since_last {
            None => true,
            Some(age) => (changed && age >= GAP) || age >= POLL,
        };
        if !due {
            return None;
        }
        if audit.last.is_none() || changed {
            audit.note = Some("Loading audit lines.".into());
        }
        audit.dirty = false;
        audit.shown = true;
        audit.in_flight = true;
        audit.last = Some(now);
        audit.route.clone_from(&route);
        Some(route)
    }
    /// Keys of the Audit view in Browse mode. True when the key is used here.
    pub fn audit_key(&mut self, key: KeyCode) -> bool {
        if self.panel != PANEL {
            return false;
        }
        let audit = &mut self.audit;
        match key {
            KeyCode::Char('f') => audit.op = (audit.op + 1) % (crate::audit::OPERATIONS.len() + 1),
            KeyCode::Char('t') => audit.since = (audit.since + 1) % SINCE.len(),
            KeyCode::Char('u') => audit.dirty = true,
            KeyCode::Char('c') => {
                audit.op = 0;
                audit.since = 0;
                return false;
            }
            _ => return false,
        }
        self.scroll = 0;
        true
    }
    /// The title and the lines of the Audit view, the newest first, filtered by the search text.
    pub fn audit_lines(&self) -> (String, Vec<Line<'static>>) {
        let audit = &self.audit;
        let search = self.search.to_lowercase();
        let rows: Vec<&Row> = audit
            .rows
            .iter()
            .filter(|row| {
                search.is_empty()
                    || [&row.when, &row.what, &row.who, &row.target, &row.why]
                        .iter()
                        .any(|text| text.to_lowercase().contains(&search))
            })
            .collect();
        let title = format!(
            "Audit ({}) | op {} | since {} | agent {}",
            rows.len(),
            audit.op_name(),
            audit.since_name(),
            self.audit_agent().unwrap_or("all")
        );
        let mut lines: Vec<Line<'static>> = audit
            .note
            .iter()
            .map(|note| Line::from(safe(note)))
            .collect();
        if audit.more && !audit.unavailable {
            lines.push(Line::from(format!(
                "More lines match than the {} loaded. Select a filter to see older lines.",
                audit.rows.len()
            )));
        }
        if !audit.unavailable {
            lines.extend(rows.iter().map(|row| {
                Line::from(safe(&format!(
                    "{} | {} | {} | {} | {}",
                    extras::local_time(&row.when),
                    row.what,
                    self.display(&row.who),
                    row.target,
                    row.why
                )))
            }));
        }
        (safe(&title), lines)
    }
}

#[cfg(test)]
#[path = "audit_tests.rs"]
mod tests;
