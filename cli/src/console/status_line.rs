//! The status box of the console (NeoTech/agent-swarm#313): feed state, health mark and last action; Ratatui widgets public API and docs/console.md.
use super::{
    model::{Mode, Model},
    view::safe,
};
use crate::error::CoorError;
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
    Frame,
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
        self.status.feed =
            "Feed current. The session ends on revoke, lost permission or 30 idle days.".into();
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
    /// Line 1: health mark and feed state. Line 2: the last action. The footer of keys is in the border.
    pub(super) fn draw_status(&self, frame: &mut Frame, area: Rect) {
        let status = &self.status;
        let mut first = Vec::new();
        if status.health.is_some() {
            first.push(Span::styled("Health unavailable", style(true)));
            first.push(Span::raw(" | "));
        }
        first.push(Span::styled(safe(&status.feed), style(status.feed_alert)));
        // The detail is last: a narrow terminal cuts it and keeps the mark and the feed state.
        if let Some(err) = &status.health {
            first.push(Span::raw(safe(&format!(
                " | health: {err}. Broker build may be stale."
            ))));
        }
        let lines = vec![
            Line::from(first),
            Line::styled(safe(&status.action), style(status.action_alert)),
        ];
        frame.render_widget(
            Paragraph::new(lines).block(
                Block::bordered()
                    .title_bottom(super::help::footer(self, area.width.saturating_sub(2))),
            ),
            area,
        );
    }
}
