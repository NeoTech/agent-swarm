//! Churning leases in the terminal console (issue #264): the churn badge, the Churning box and the release reason, from the `churn` list of the /console snapshot as worker/src/web_console_churn.ts shows them; Ratatui public API.
use super::{extras, model::Model, view::safe};
use jiff::Timestamp;
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
    Frame,
};
use serde_json::Value;

/// The most rows of the Churning box, borders included; the fleet keeps the rest.
const MAX_ROWS: u16 = 8;

/// A churn item that the console can show. An older broker sends no list; a bad item is skipped.
fn valid(item: &Value) -> bool {
    item["key"].is_string()
        && item["cycles"].is_u64()
        && item["last_ms"].is_number()
        && item["agents"].is_array()
}

impl Model {
    /// The valid churn items of the snapshot, in broker order (the last release first).
    pub(super) fn churn(&self) -> Vec<&Value> {
        self.data["churn"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| valid(item))
            .collect()
    }
    fn churns(&self, key: &str) -> bool {
        self.churn().iter().any(|item| item["key"] == key)
    }
    /// One lease line of the fleet or the Leases view, with a red `churn` badge for a churning key.
    pub(super) fn lease_line(&self, text: String, lease: &Value, color: Color) -> Line<'static> {
        let mut spans = vec![Span::styled(safe(&text), Style::default().fg(color))];
        if self.churns(lease["key"].as_str().unwrap_or("")) {
            spans.push(Span::styled(" churn", Style::default().fg(Color::Red)));
        }
        Line::from(spans)
    }
    /// The lines of the Churning box: the key, the cycles, the agents, the last time,
    /// the last reason, and the count of each reason on a second line.
    pub(super) fn churn_lines(&self) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        for item in self.churn() {
            let agents: Vec<String> = item["agents"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|id| self.display(id))
                .collect();
            let last = item["last_ms"]
                .as_i64()
                .and_then(|ms| Timestamp::from_millisecond(ms).ok())
                .map_or_else(
                    || "unknown".into(),
                    |at| extras::short_time(&at.to_string()),
                );
            let mut text = format!(
                "{} · {} cycles · {} · last {last}",
                item["key"].as_str().unwrap_or(""),
                item["cycles"],
                agents.join(", ")
            );
            if let Some(reason) = item["last_reason"].as_str() {
                text.push_str(&format!(" · last reason: {reason}"));
            }
            lines.push(Line::from(safe(&text)));
            let reasons: Vec<String> = item["reasons"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    Some(format!(
                        "{} ({})",
                        entry["reason"].as_str()?,
                        entry["count"].as_u64()?
                    ))
                })
                .collect();
            if !reasons.is_empty() {
                lines.push(Line::styled(
                    safe(&format!("  Reasons: {}", reasons.join("; "))),
                    Style::default().fg(Color::DarkGray),
                ));
            }
        }
        lines
    }
}

/// The release reason after a lease key in the message list: ` - <reason>`, or nothing.
pub(super) fn reason(event: &Value) -> String {
    event["reason"]
        .as_str()
        .map(|reason| format!(" - {reason}"))
        .unwrap_or_default()
}

/// Draw the Churning box at the top of the fleet column when a lease churns.
/// It returns the area that is left for the fleet list.
pub(super) fn draw_box(frame: &mut Frame, model: &Model, area: Rect) -> Rect {
    let lines = model.churn_lines();
    if lines.is_empty() {
        return area;
    }
    let rows = u16::try_from(lines.len())
        .unwrap_or(u16::MAX)
        .saturating_add(2)
        .min(MAX_ROWS)
        .min(area.height / 2);
    let parts = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(rows), Constraint::Min(0)])
        .split(area);
    let title = format!("Churning ({})", model.churn().len());
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::bordered()
                .title(title)
                .border_style(Style::default().fg(Color::Red)),
        ),
        parts[0],
    );
    parts[1]
}

#[cfg(test)]
#[path = "churn_tests.rs"]
mod tests;
