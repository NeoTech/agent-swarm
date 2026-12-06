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
    /// A failed snapshot read. A suspended session (#303) shows the broker reason and what to
    /// do; the view and the draft stay, and the next good snapshot clears it.
    pub(super) fn feed_failed(&mut self, err: &CoorError) {
        self.feed_warn(match super::ended::suspended(err) {
            Some(text) => super::ended::suspended_status(text),
            None => format!("Feed unavailable: {err}. The view is stale."),
        });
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
    /// takes more rows, up to about half of the screen. A longer one is cut with a `…` mark.
    pub(super) fn status_lines(&self, width: u16, height: u16) -> Vec<Line<'static>> {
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
        let most = usize::from(height / 2).saturating_sub(1).max(STATUS_ROWS);
        footer_rows(parts, usize::from(width), most, |room| {
            super::help::footer(self, u16::try_from(room).unwrap_or(u16::MAX))
        })
    }
}

const SEPARATOR: &str = " | ";
/// The status can always take this many rows; the keys can take one more.
const STATUS_ROWS: usize = 3;
/// A cut takes this many characters at a time, and a cut part keeps at least as many.
const STEP: usize = 8;

type Row = (Vec<Span<'static>>, usize);

fn row(text: String, style: Style) -> Row {
    let used = Span::raw(text.as_str()).width();
    (vec![Span::styled(text, style)], used)
}

/// Put each status part after the one before it. A part that is wider than a row starts on the
/// current row, so that a short part does not cost the long one a row.
fn flow(parts: &[(String, Style)], width: usize) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for (text, style) in parts {
        let wide = Span::raw(text.as_str()).width();
        let mut rest = text.as_str();
        if let Some((spans, used)) = rows.last_mut() {
            let room = width.saturating_sub(*used + SEPARATOR.len());
            let word = Span::raw(text.split(' ').next().unwrap_or("")).width();
            if wide <= room || (wide > width && word <= room && room > 0) {
                let head = super::help::wrap(text, room).swap_remove(0);
                rest = text.get(head.len()..).unwrap_or("").trim_start();
                *used += SEPARATOR.len() + Span::raw(head.as_str()).width();
                spans.push(Span::raw(SEPARATOR));
                spans.push(Span::styled(head, *style));
                if rest.is_empty() {
                    continue;
                }
            }
        }
        rows.extend(
            super::help::wrap(rest, width)
                .into_iter()
                .map(|text| row(text, *style)),
        );
    }
    rows
}

/// The rows of the status, at most `most`. While they do not fit, cut the longest part.
fn fitted(mut parts: Vec<(String, Style)>, width: usize, most: usize) -> Vec<Row> {
    let full: Vec<String> = parts.iter().map(|(text, _)| text.clone()).collect();
    let mut keep: Vec<usize> = full.iter().map(|text| text.chars().count()).collect();
    loop {
        let rows = flow(&parts, width);
        let longest = (0..keep.len()).max_by_key(|at| keep[*at]);
        match longest {
            Some(at) if rows.len() > most && keep[at] > STEP => {
                keep[at] = keep[at].saturating_sub(STEP).max(STEP);
                parts[at].0 = super::help::elide(&full[at], keep[at]);
            }
            _ => return rows,
        }
    }
}

/// The status rows, then the keys beside the last one or on their own row. `keys` gives the key
/// list that fits in a number of columns.
fn footer_rows(
    parts: Vec<(String, Style)>,
    width: usize,
    most: usize,
    keys: impl Fn(usize) -> String,
) -> Vec<Line<'static>> {
    let mut rows = fitted(parts, width, most);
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
