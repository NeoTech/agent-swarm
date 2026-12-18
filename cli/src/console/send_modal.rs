//! The send modal over the current view (NeoTech/agent-swarm#300); Ratatui widgets public API and docs/console.md.
//! Its key line comes from the key table (keys.rs), so it names only keys that act now.
use super::{
    help,
    model::{Mode, Model},
    status_line,
    view::safe,
};
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
    widgets::{Block, Clear, Paragraph},
    Frame,
};

const WIDTH: u16 = 76;
/// The most rows of the matches and of the body.
const MATCHES: usize = 5;
const BODY: usize = 6;
/// The body keeps this many rows when the terminal has them, so the box does not jump.
const BODY_MIN: usize = 3;
const NOTICE: &str = "Each channel reader can read each message. Addressing is not access control.";

fn wrapped(text: &str, width: usize, style: Style) -> Vec<Line<'static>> {
    help::wrap(&safe(text), width)
        .into_iter()
        .map(|row| Line::styled(row, style))
        .collect()
}

/// The result or the question of the send, above the notice.
fn info(model: &Model) -> (String, Style) {
    let plain = Style::default();
    // A group send (#508) shows its question and its result list here.
    let group = model.group.note.as_ref();
    match (&model.mode, &model.refusal) {
        (Mode::Sent(_), _) if group.is_some() => (
            group.cloned().unwrap_or_default(),
            plain.add_modifier(Modifier::BOLD),
        ),
        (Mode::Confirm, _) if model.in_group() => (group.cloned().unwrap_or_default(), plain),
        (Mode::Sent(_), _) => (
            format!("Sent to {}. Message stored.", model.target),
            plain.add_modifier(Modifier::BOLD),
        ),
        (Mode::Sending, _) => ("Sending; the broker must confirm storage.".into(), plain),
        (Mode::Confirm, _) => ("Send to the whole fleet?".into(), plain),
        (_, Some(reason)) => (reason.clone(), status_line::style(true)),
        _ => (String::new(), plain),
    }
}

/// The text in at most `most` rows, with a `…` mark at a cut.
fn fitted(text: &str, width: usize, most: usize, style: Style) -> Vec<Line<'static>> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut keep = text.chars().count();
    let mut rows = wrapped(text, width, style);
    while rows.len() > most && keep > 1 {
        keep -= 1;
        rows = wrapped(&help::elide(text, keep), width, style);
    }
    rows
}

/// The matches of the To field, in a window of `rows` that has the recipient.
fn matches(model: &Model, rows: usize) -> Vec<Line<'static>> {
    if rows == 0 {
        return Vec::new();
    }
    let found = model.matches_of_query();
    if found.is_empty() {
        return vec![Line::from("  No match: the text is the address.")];
    }
    let at = found.iter().position(|(id, _)| *id == model.target);
    let first = at.map_or(0, |at| (at + 1).saturating_sub(rows));
    found
        .iter()
        .enumerate()
        .skip(first)
        .take(rows)
        .map(|(index, (id, _))| {
            let mark = if Some(index) == at { "> " } else { "  " };
            Line::from(safe(&format!("{mark}{}", model.recipient(id))))
        })
        .collect()
}

fn to_line(model: &Model) -> String {
    let name = if model.target.is_empty() {
        "(none)".to_owned()
    } else {
        model.recipient(&model.target)
    };
    // The search text is before the arrow and the recipient is after it. A send that waits for
    // its retry has no search.
    if model.mode == Mode::Target && model.nonce.is_none() {
        format!("To: {}_  ->  {name}", model.query)
    } else {
        format!("To: {name}")
    }
}

/// Centred in `view`. The matches and the body get fewer rows on a small terminal.
pub(super) fn draw(frame: &mut Frame, model: &Model, view: Rect) {
    if !matches!(
        model.mode,
        Mode::Target | Mode::Compose | Mode::Confirm | Mode::Sending | Mode::Sent(_)
    ) {
        return;
    }
    let width = WIDTH.min(view.width);
    let inner = usize::from(width.saturating_sub(2));
    let room = usize::from(view.height.saturating_sub(2));
    let (text, style) = info(model);
    let mut notice = wrapped(NOTICE, inner, Style::default().add_modifier(Modifier::DIM));
    // A long reason must leave the To line, one body row and the key line. On a low screen it
    // takes the place of the notice.
    let least = wrapped(&text, inner, style).len().min(2);
    if !text.is_empty() && room < 4 + notice.len() + least {
        notice.clear();
    }
    let most = room.saturating_sub(4 + notice.len()).max(1);
    let info = fitted(&text, inner, most, style);
    let cursor = if model.mode == Mode::Compose { "_" } else { "" };
    let body = help::wrap(&safe(&format!("{}{cursor}", model.body)), inner);
    // The To line, the Message line and the key line are always there.
    let free = room.saturating_sub(3 + info.len() + notice.len());
    // A send that waits for its retry has a fixed recipient, so it has no matches.
    let list = if model.mode == Mode::Target && model.nonce.is_none() {
        matches(model, MATCHES.min(free.saturating_sub(1)))
    } else {
        Vec::new()
    };
    let most = BODY.min(free.saturating_sub(list.len())).max(1);
    let shown = body.len().clamp(BODY_MIN.min(most), most);

    let mut lines = vec![Line::from(safe(&to_line(model)))];
    lines.extend(list);
    lines.push(Line::from("Message:"));
    // The end of a long text stays on the screen: that is where the typing is.
    let mut text: Vec<Line> = body
        .iter()
        .skip(body.len().saturating_sub(shown))
        .map(|row| Line::from(row.clone()))
        .collect();
    text.resize(shown, Line::default());
    lines.extend(text);
    lines.extend(info);
    lines.extend(notice);
    lines.push(Line::from(help::footer(model, width.saturating_sub(2))));

    let height = u16::try_from(lines.len() + 2)
        .unwrap_or(u16::MAX)
        .min(view.height);
    let area = Rect {
        x: view.x + (view.width - width) / 2,
        y: view.y + (view.height - height) / 2,
        width,
        height,
    };
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines).block(Block::bordered().title("Send")),
        area,
    );
}
