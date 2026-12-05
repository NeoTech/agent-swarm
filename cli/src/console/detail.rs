//! The detail of the selected agent, message or line (NeoTech/agent-swarm#310); Ratatui Paragraph widget public API and docs/console.md.
use super::{cursor::Focus, fleet, model::Model, pane, view::safe};
use crate::message;
use ratatui::{
    layout::Rect,
    style::{Color, Style},
    text::Line,
    widgets::{Block, Paragraph, Wrap},
    Frame,
};

/// The message under the cursor as pretty JSON.
pub(super) fn json(model: &Model) -> Vec<Line<'static>> {
    let visible = model.visible();
    let seqs: Vec<u64> = visible
        .iter()
        .map(|m| message::seq_of(m).unwrap_or(0))
        .collect();
    let text = visible
        .get(model.message_at(&seqs))
        .and_then(|value| serde_json::to_string_pretty(value).ok())
        .unwrap_or_else(|| "No message selected.".into());
    text.lines()
        .map(|line| {
            Line::styled(
                safe(line),
                Style::default().fg(if line.contains(':') {
                    Color::Cyan
                } else {
                    Color::Yellow
                }),
            )
        })
        .collect()
}

pub(super) fn paragraph(frame: &mut Frame, area: Rect, lines: Vec<Line>, block: Block) {
    let panel = Paragraph::new(lines).wrap(Wrap { trim: false });
    frame.render_widget(panel.block(block), area);
}

fn agent_lines(model: &Model) -> Vec<Line<'static>> {
    match model.agents().get(model.selected) {
        Some(agent) => fleet::full(model, agent, &[]),
        None => vec![Line::from("No agent selected.")],
    }
}

/// The selected agent, in the place of the pane `side`; the title names it.
pub(super) fn agent(frame: &mut Frame, model: &Model, area: Rect, side: Focus) {
    let title = format!("Agent {} | Esc closes", safe(&model.display(model.agent())));
    let block = pane::block(model, side, title);
    paragraph(frame, area, agent_lines(model), block);
}

/// The third column of a wide terminal. It follows the selection of the focused pane.
pub(super) fn column(frame: &mut Frame, model: &Model, area: Rect) {
    let (what, lines) = if model.cursor.focus == Focus::Fleet {
        ("agent", agent_lines(model))
    } else if model.panel == 0 {
        ("message", json(model))
    } else {
        let mut rows = model.pane_rows();
        let at = rows.at(model.cursor.line.as_ref());
        let line = if at < rows.items.len() {
            rows.items.swap_remove(at).line
        } else {
            Line::from("No line selected.")
        };
        ("line", vec![line])
    };
    let block = Block::bordered().title(format!("Detail: {what}"));
    paragraph(frame, area, lines, block);
}
