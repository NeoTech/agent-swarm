//! The status footer of the console (NeoTech/agent-swarm#313, #310): health mark, feed state, last action and keys; Ratatui widgets public API and docs/console.md.
use super::{
    model::{Mode, Model},
    view::safe,
};
use crate::error::CoorError;
use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use serde_json::Value;
use std::time::{Duration, Instant};

/// A result of an action stays this long, if no newer action replaces it.
const ACTION_TIME: Duration = Duration::from_secs(30);

/// Each part has one writer, so one part cannot remove another.
#[derive(Default)]
pub(super) struct Status {
    /// The state of the feed. Only a snapshot or a feed failure sets it.
    feed: String,
    feed_alert: bool,
    /// The error of the last health read, while the health reads fail.
    health: Option<String>,
    /// The result of the last action, or the question that waits for a key.
    action: String,
    action_alert: bool,
    /// When the action line goes away; `None` for a question or an operation in progress.
    until: Option<Instant>,
}

impl Status {
    pub(super) fn connecting() -> Self {
        Self {
            feed: "Connecting".into(),
            ..Self::default()
        }
    }
}

/// Bold red for an error or a refusal.
pub(super) fn style(alert: bool) -> Style {
    if alert {
        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    }
}

impl Model {
    pub(super) fn feed_current(&mut self) {
        self.status.feed = "Feed current.".into();
        self.status.feed_alert = false;
    }
    /// A stale feed or a retention gap.
    pub(super) fn feed_warn(&mut self, text: String) {
        self.status.feed = text;
        self.status.feed_alert = true;
    }
    pub(super) fn health_read(&mut self, answer: Result<Value, CoorError>) {
        match answer {
            Ok(health) => {
                self.health = health;
                self.status.health = None;
            }
            Err(err) => self.status.health = Some(err.to_string()),
        }
    }
    fn action(&mut self, text: String, alert: bool, until: Option<Instant>) {
        self.status.action = text;
        self.status.action_alert = alert;
        self.status.until = until;
    }
    /// The result of an action.
    pub(super) fn say(&mut self, text: String) {
        self.action(text, false, Some(Instant::now() + ACTION_TIME));
    }
    /// An error or a refusal. It shows in red.
    pub(super) fn warn(&mut self, text: String) {
        self.action(text, true, Some(Instant::now() + ACTION_TIME));
    }
    /// A question or an operation in progress: it stays until the next action.
    pub(super) fn ask(&mut self, text: String) {
        self.action(text, false, None);
    }
    pub(super) fn expire(&mut self, now: Instant) {
        if self.status.until.is_some_and(|until| now >= until) {
            self.action(String::new(), false, None);
        }
        // Issue #300: the send modal closes after it showed the result.
        if matches!(self.mode, Mode::Sent(until) if now >= until) {
            self.mode = Mode::Browse;
        }
    }
    /// The footer: the status, then the keys on the same line (#310). A status that does not fit
    /// takes more rows, so that no reason and no diagnostic is cut.
    pub(super) fn status_lines(&self, width: u16) -> Vec<Line<'static>> {
        let status = &self.status;
        let mut parts = Vec::new();
        if status.health.is_some() {
            parts.push(("Health unavailable".to_owned(), style(true)));
        }
        parts.push((safe(&status.feed), style(status.feed_alert)));
        if !status.action.is_empty() {
            parts.push((safe(&status.action), style(status.action_alert)));
        }
        if let Some(err) = &status.health {
            let detail = format!("health: {err}. Broker build may be stale.");
            parts.push((safe(&detail), Style::default()));
        }
        footer_rows(parts, usize::from(width), |room| {
            super::help::footer(self, u16::try_from(room).unwrap_or(u16::MAX))
        })
    }
}

const SEPARATOR: &str = " | ";
/// The most rows of the status; the keys can take one more.
const STATUS_ROWS: usize = 3;

/// Put each status part on the current row, or on its own rows. `keys` gives the key list that
/// fits in a number of columns.
fn footer_rows(
    parts: Vec<(String, Style)>,
    width: usize,
    keys: impl Fn(usize) -> String,
) -> Vec<Line<'static>> {
    let mut rows: Vec<(Vec<Span<'static>>, usize)> = Vec::new();
    for (text, style) in parts {
        let wide = Span::raw(text.as_str()).width();
        match rows.last_mut() {
            Some((spans, used)) if *used + SEPARATOR.len() + wide <= width => {
                spans.push(Span::raw(SEPARATOR));
                spans.push(Span::styled(text, style));
                *used += SEPARATOR.len() + wide;
            }
            _ => rows.extend(super::help::wrap(&text, width).into_iter().map(|row| {
                let used = Span::raw(row.as_str()).width();
                (vec![Span::styled(row, style)], used)
            })),
        }
    }
    rows.truncate(STATUS_ROWS);
    let used = rows.last().map_or(0, |(_, used)| *used + SEPARATOR.len());
    let beside = keys(width.saturating_sub(used));
    match rows.last_mut() {
        Some((spans, _)) if !beside.is_empty() && used + beside.len() <= width => {
            spans.push(Span::raw(SEPARATOR));
            spans.push(Span::raw(beside));
        }
        _ => {
            let own = keys(width);
            if !own.is_empty() {
                rows.push((vec![Span::raw(own)], 0));
            }
        }
    }
    rows.into_iter()
        .map(|(spans, _)| Line::from(spans))
        .collect()
}
