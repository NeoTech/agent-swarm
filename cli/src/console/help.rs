//! The footer and the help overlay, made from the key table (NeoTech/agent-swarm#311); Ratatui widgets public API and docs/console.md.
use super::{
    keys::{self, Action, Group, Key},
    model::Model,
};
use ratatui::{
    layout::Rect,
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
    Frame,
};
use std::cell::Cell;

/// The widest help box. A wider terminal keeps the panes visible at both sides.
const WIDTH: u16 = 90;
/// A narrower strip at a side shows only cut text, so the help takes the full width instead.
const SIDE: u16 = 10;
const SEPARATOR: &str = " | ";

/// The scroll of the help overlay. The draw knows the size, so it writes the limits for the keys.
#[derive(Default)]
pub(super) struct Scroll {
    pub top: u16,
    last: Cell<u16>,
    page: Cell<u16>,
}

impl Scroll {
    /// Keep the limits of a draw of `rows` rows in `height`, and give the first row.
    pub fn fit(&self, rows: usize, height: usize) -> usize {
        let narrow = |count: usize| u16::try_from(count).unwrap_or(u16::MAX);
        let last = narrow(rows).saturating_sub(narrow(height));
        self.last.set(last);
        self.page.set(narrow(height));
        usize::from(self.top.min(last))
    }
    /// True when the last draw had more rows than it showed.
    pub fn scrolls(&self) -> bool {
        self.last.get() > 0
    }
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
    // A viewer cannot send, so the footer does not offer it. A waiting retry holds some keys.
    !keys::held(model, key.action)
        && (key.action != Action::Unread || !model.unread_persons().is_empty())
        && (model.can_send
            || !matches!(
                key.action,
                Action::Message | Action::Broadcast | Action::Template
            ))
}

/// One line of at most `width` columns: the most used keys of the live contexts, `?` last.
pub(super) fn footer(model: &Model, width: u16) -> String {
    let mut live: Vec<&Key> = keys::contexts(model)
        .iter()
        .flat_map(|context| keys::KEYS.iter().filter(move |key| key.context == *context))
        .filter(|key| !key.label.is_empty() && usable(model, key))
        .collect();
    live.sort_by_key(|key| key.rank);
    // Issue #321: the layout key names the layout of now.
    let part = |key: &&Key| match key.action {
        Action::Layout => format!("{} {}", key.name, model.arrange.name()),
        _ => format!("{} {}", key.name, key.label),
    };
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
            Group::Global => {
                lines.push("  The session ends on revoke, lost permission or 30 idle days.".into())
            }
            Group::Messages => lines.push(
                "  Marks: → sent by you | < received | * to all | - lease or event | ↳ answer"
                    .into(),
            ),
            Group::Audit => lines
                .push("  Space, and / with the view focus, also filter the audit lines.".into()),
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

/// The screen columns of one character, as Ratatui draws it.
fn columns(c: char) -> usize {
    Span::raw(c.encode_utf8(&mut [0; 4]) as &str).width()
}

/// Break one line at spaces, so that the number of screen rows is known for the scroll.
pub(super) fn wrap(line: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![line.to_owned()];
    }
    let mut rows = Vec::new();
    let mut rest: Vec<char> = line.chars().collect();
    loop {
        // The first character that does not fit in the row.
        let mut used = 0;
        let Some(over) = rest.iter().position(|c| {
            used += columns(*c);
            used > width
        }) else {
            break;
        };
        // The last character is wider than the row: it is a row of its own.
        if over == 0 && rest.len() == 1 {
            break;
        }
        let space = rest[..=over].iter().rposition(|c| *c == ' ');
        // A word that is longer than the row is cut. A wide glyph in one column still moves on.
        let cut = space
            .filter(|at| rest[..*at].iter().any(|c| *c != ' '))
            .unwrap_or(over.max(1));
        rows.push(rest[..cut].iter().collect());
        rest.drain(..cut);
        while rest.first() == Some(&' ') {
            rest.remove(0);
        }
    }
    rows.push(rest.into_iter().collect());
    rows
}

/// `text` in at most `keep` characters. `…` marks the cut in the middle, so that the start and
/// the end (the retry advice, the typed search) stay.
pub(super) fn elide(text: &str, keep: usize) -> String {
    let all = text.chars().count();
    if all <= keep {
        return text.to_owned();
    }
    let head = keep.saturating_sub(1) / 2;
    let tail = keep.saturating_sub(1 + head);
    let mut cut: String = text.chars().take(head).collect();
    cut.push('…');
    cut.extend(text.chars().skip(all - tail));
    cut
}

/// The overlay, centred over the panes. The header and the footer stay.
pub(super) fn draw(frame: &mut Frame, model: &Model, panes: Rect) {
    let width = if panes.width < WIDTH + 2 * SIDE {
        panes.width
    } else {
        WIDTH
    };
    let area = Rect {
        x: panes.x + (panes.width - width) / 2,
        width,
        ..panes
    };
    let inner = usize::from(area.width.saturating_sub(2));
    let rows: Vec<String> = text().iter().flat_map(|line| wrap(line, inner)).collect();
    let height = area.height.saturating_sub(2);
    let top = model.help_scroll.fit(rows.len(), usize::from(height));
    let top = u16::try_from(top).unwrap_or(u16::MAX);
    let lines: Vec<Line> = rows.into_iter().map(Line::from).collect();
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .scroll((top, 0))
            .block(Block::bordered().title("Help | Up/Down PgUp/PgDn scroll | ? or Esc closes")),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_counts_display_columns() {
        // Each of these glyphs takes two columns.
        assert_eq!(wrap("漢字漢字漢", 4), ["漢字", "漢字", "漢"]);
        assert_eq!(wrap("ab 漢字 cd", 5), ["ab", "漢字", "cd"]);
        // A combining mark takes no column.
        assert_eq!(wrap("e\u{301}e\u{301}", 2), ["e\u{301}e\u{301}"]);
        // A glyph that is wider than the row does not stop the wrap.
        assert_eq!(wrap("漢字", 1), ["漢", "字"]);
        assert_eq!(wrap("one two", 7), ["one two"]);
    }
}
