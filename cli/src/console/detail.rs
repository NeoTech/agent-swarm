//! The detail pane: wrap, scroll and links of the agent, message or line detail (NeoTech/agent-swarm#310, #312); Ratatui Paragraph widget public API and docs/console.md.
use super::{cursor::Focus, detail_text, help, model::Model, pane, term::Spot, view::safe};
use ratatui::{
    layout::Rect,
    text::{Line, Span},
    widgets::{Block, Paragraph},
    Frame,
};

/// One line of a detail. `link` is the URL that the text of the line is.
pub(super) struct Row {
    pub line: Line<'static>,
    pub link: Option<String>,
}

impl From<Line<'static>> for Row {
    fn from(line: Line<'static>) -> Self {
        Self { line, link: None }
    }
}

impl Row {
    pub fn text(text: impl Into<String>) -> Self {
        Line::from(text.into()).into()
    }
    pub fn url(url: String) -> Self {
        Self {
            line: Line::from(format!("  {url}")),
            link: Some(url),
        }
    }
}

/// Break a line into screen rows and keep the style of each span.
fn wrapped(line: Line<'static>, width: usize) -> Vec<Line<'static>> {
    if line.width() <= width {
        return vec![line];
    }
    let mut source = line
        .spans
        .iter()
        .flat_map(|span| span.content.chars().map(move |c| (c, span.style)));
    help::wrap(&line.to_string(), width)
        .into_iter()
        .map(|row| {
            let mut spans: Vec<Span<'static>> = Vec::new();
            for wanted in row.chars() {
                // The wrap drops only the spaces at a break.
                let Some((_, style)) = source.by_ref().find(|(c, _)| *c == wanted) else {
                    break;
                };
                match spans.last_mut() {
                    Some(last) if last.style == style => last.content.to_mut().push(wanted),
                    _ => spans.push(Span::styled(wanted.to_string(), style)),
                }
            }
            Line::from(spans).style(line.style)
        })
        .collect()
}

/// Draw the rows in `area`. An open detail scrolls; a detail that only follows the selection
/// starts at its top. The visible parts of each URL go to the links of this draw.
fn show(frame: &mut Frame, model: &Model, area: Rect, block: Block, rows: Vec<Row>, open: bool) {
    let width = usize::from(area.width.saturating_sub(2)).max(1);
    let height = usize::from(area.height.saturating_sub(2));
    let rows: Vec<Row> = rows
        .into_iter()
        .flat_map(|row| {
            let link = row.link;
            wrapped(row.line, width).into_iter().map(move |line| Row {
                line,
                link: link.clone(),
            })
        })
        .collect();
    let more = rows.len() > height;
    let top = if open {
        model.detail_scroll.fit(rows.len(), height)
    } else {
        0
    };
    let block = match (more, open) {
        (true, true) => block.title_bottom("PgUp/PgDn scroll"),
        (true, false) => block.title_bottom("more below"),
        (false, _) => block,
    };
    let mut lines = Vec::new();
    for (at, row) in rows.into_iter().skip(top).take(height).enumerate() {
        if let (Some(url), Ok(at)) = (row.link, u16::try_from(at)) {
            let text = row.line.to_string();
            let shown = text.trim_start();
            let indent = u16::try_from(text.len() - shown.len()).unwrap_or(0);
            model.links.borrow_mut().push(Spot {
                x: area.x + 1 + indent,
                y: area.y + 1 + at,
                text: shown.to_owned(),
                url,
            });
        }
        lines.push(row.line);
    }
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// The selected agent, in the place of the pane `side`; the title names it.
pub(super) fn agent(frame: &mut Frame, model: &Model, area: Rect, side: Focus) {
    let block = pane::block(model, side, agent_title(model));
    show(frame, model, area, block, detail_text::agent(model), true);
}

fn agent_title(model: &Model) -> String {
    format!("Agent {} | Esc closes", safe(&model.display(model.agent())))
}

/// The message under the cursor, opened, in the place of the pane or of the detail column.
pub(super) fn message(frame: &mut Frame, model: &Model, area: Rect, note: &str) {
    let block = pane::block(model, Focus::View, message_title(model, note));
    show(frame, model, area, block, detail_text::message(model), true);
}

fn message_title(model: &Model, note: &str) -> String {
    let name = match model.selected_message() {
        _ if model.raw => "JSON".to_owned(),
        Some(message) => message["seq"].to_string(),
        None => String::new(),
    };
    format!("Message {name}{note} | Esc closes")
}

/// The third column of a wide terminal. It follows the selection of the focused pane, and it
/// holds a detail that Enter opened. It never has the thick border: a pane beside it has it.
pub(super) fn column(frame: &mut Frame, model: &Model, area: Rect) {
    if model.profile {
        let block = Block::bordered().title(agent_title(model));
        return show(frame, model, area, block, detail_text::agent(model), true);
    }
    if model.expanded && model.panel == 0 && model.cursor.focus == Focus::View {
        let block = Block::bordered().title(message_title(model, ""));
        return show(frame, model, area, block, detail_text::message(model), true);
    }
    let (what, rows) = if model.cursor.focus == Focus::Fleet {
        ("agent", detail_text::agent(model))
    } else if model.panel == 0 {
        ("message", detail_text::message(model))
    } else {
        let mut rows = model.pane_rows();
        let at = rows.at(model.cursor.line.as_ref());
        let line = if at < rows.items.len() {
            rows.items.swap_remove(at).line
        } else {
            Line::from("No line selected.")
        };
        ("line", vec![line.into()])
    };
    let block = Block::bordered().title(format!("Detail: {what}"));
    show(frame, model, area, block, rows, false);
}
