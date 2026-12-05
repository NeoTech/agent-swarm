//! The footer and the help overlay, made from the key table (NeoTech/agent-swarm#311); Ratatui widgets public API and docs/console.md.
use super::{
    keys::{self, Action, Group, Key},
    model::Model,
};
use ratatui::{
    layout::Rect,
    text::Line,
    widgets::{Block, Clear, Paragraph},
    Frame,
};
use std::cell::Cell;

/// The widest help box. A wider terminal keeps the panes visible at both sides.
const WIDTH: u16 = 90;
const SEPARATOR: &str = " | ";

/// The scroll of the help overlay. The draw knows the size, so it writes the limits for the keys.
#[derive(Default)]
pub(super) struct Scroll {
    pub top: u16,
    last: Cell<u16>,
    page: Cell<u16>,
}

impl Scroll {
    /// Move by one line or by one page, and stop at the two ends.
    pub fn move_by(&mut self, down: bool, page: bool) {
        let step = if page { self.page.get().max(1) } else { 1 };
        self.top = if down {
            self.top.saturating_add(step).min(self.last.get())
        } else {
            self.top.min(self.last.get()).saturating_sub(step)
        };
    }
}

fn usable(model: &Model, key: &Key) -> bool {
    // A viewer cannot send, so the footer does not offer it.
    model.can_send
        || !matches!(
            key.action,
            Action::Message | Action::Broadcast | Action::Template
        )
}

/// One line of at most `width` columns: the most used keys of the live contexts, `?` last.
pub(super) fn footer(model: &Model, width: u16) -> String {
    let mut live: Vec<&Key> = keys::contexts(model)
        .iter()
        .flat_map(|context| keys::KEYS.iter().filter(move |key| key.context == *context))
        .filter(|key| !key.label.is_empty() && usable(model, key))
        .collect();
    live.sort_by_key(|key| key.rank);
    let part = |key: &&Key| format!("{} {}", key.name, key.label);
    let last = live.iter().find(|key| key.name == "?").map(part);
    // Each part before `?` needs its separator.
    let reserved = last.as_ref().map_or(0, |text| text.len() + SEPARATOR.len());
    let mut line = String::new();
    for text in live.iter().filter(|key| key.name != "?").map(part) {
        let gap = if line.is_empty() { "" } else { SEPARATOR };
        if line.len() + gap.len() + text.len() + reserved > usize::from(width) {
            break;
        }
        line.push_str(gap);
        line.push_str(&text);
    }
    match last {
        Some(text) if line.is_empty() => text,
        Some(text) => line + SEPARATOR + &text,
        None => line,
    }
}

/// The help text: the keys in groups, then the role help that the web console also shows.
pub(super) fn text() -> Vec<String> {
    let mut lines = Vec::new();
    for (group, title) in keys::GROUPS {
        lines.push(title.to_owned());
        lines.extend(
            keys::KEYS
                .iter()
                .filter(|key| key.group == group && !key.help.is_empty())
                .map(|key| format!("  {:<10} {}", key.name, key.help)),
        );
        match group {
            Group::Messages => lines
                .push("  Marks: → sent by you | < received | * to all | - lease or event".into()),
            Group::Audit => lines.push("  Space and / also filter the audit lines.".into()),
            _ => {}
        }
    }
    lines.push(String::new());
    lines.push("Roles".into());
    let roles: Vec<String> = serde_json::from_str(include_str!(
        "../../../worker/src/console_help.json"
    ))
    .unwrap_or_else(|_| vec!["Role help is unavailable: invalid embedded help text.".into()]);
    lines.extend(roles);
    lines
}

/// Break one line at spaces, so that the number of screen rows is known for the scroll.
fn wrap(line: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    let mut rest: Vec<char> = line.chars().collect();
    while width > 0 && rest.len() > width {
        let space = rest[..=width].iter().rposition(|c| *c == ' ');
        // A word that is longer than the row is cut.
        let cut = space
            .filter(|at| rest[..*at].iter().any(|c| *c != ' '))
            .unwrap_or(width);
        rows.push(rest[..cut].iter().collect());
        rest.drain(..cut);
        while rest.first() == Some(&' ') {
            rest.remove(0);
        }
    }
    rows.push(rest.into_iter().collect());
    rows
}

/// The overlay, centred over the panes. The header, the send box and the status box stay.
pub(super) fn draw(frame: &mut Frame, model: &Model, panes: Rect) {
    let width = panes.width.min(WIDTH);
    let area = Rect {
        x: panes.x + (panes.width - width) / 2,
        width,
        ..panes
    };
    let inner = usize::from(area.width.saturating_sub(2));
    let rows: Vec<String> = text().iter().flat_map(|line| wrap(line, inner)).collect();
    let height = area.height.saturating_sub(2);
    let last = u16::try_from(rows.len())
        .unwrap_or(u16::MAX)
        .saturating_sub(height);
    model.help_scroll.last.set(last);
    model.help_scroll.page.set(height);
    let top = model.help_scroll.top.min(last);
    let lines: Vec<Line> = rows.into_iter().map(Line::from).collect();
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .scroll((top, 0))
            .block(Block::bordered().title("Help | Up/Down PgUp/PgDn scroll | ? or Esc closes")),
        area,
    );
}
