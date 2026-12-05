//! The view pane of the console and the cursor mark of both panes (NeoTech/agent-swarm#309); Ratatui List widget public API and docs/console.md.
use super::{
    cursor::Focus,
    extras, feed, help,
    model::{Model, ROLES},
    view::{field, safe},
};
use crate::message;
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, BorderType, List, ListItem, ListState, Paragraph, Wrap},
    Frame,
};

/// The mark before the line under a cursor.
const MARK: &str = "> ";

/// One line of a view other than Messages. The key finds the line again after a snapshot.
pub(super) struct Item {
    pub key: String,
    pub line: Line<'static>,
}

impl Item {
    fn new(key: String, line: Line<'static>) -> Self {
        Self { key, line }
    }
    fn text(line: String) -> Self {
        Self::new(line.clone(), Line::from(line))
    }
}

pub(super) struct Rows {
    pub title: String,
    pub items: Vec<Item>,
}

impl Rows {
    /// The index of the cursor line: the item with the same key that is nearest to the old index.
    pub fn at(&self, cursor: Option<&(usize, String)>) -> usize {
        let Some((index, key)) = cursor else {
            return 0;
        };
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.key == *key)
            .map(|(at, _)| at)
            .min_by_key(|at| at.abs_diff(*index))
            .unwrap_or_else(|| (*index).min(self.items.len().saturating_sub(1)))
    }
}

/// A pane border. The focused pane has a thick border and a bold title.
pub(super) fn block(model: &Model, pane: Focus, title: String) -> Block<'static> {
    let block = Block::bordered().title(title);
    if model.cursor.focus == pane {
        block
            .border_type(BorderType::Thick)
            .title_style(Style::default().add_modifier(Modifier::BOLD))
    } else {
        block
    }
}

/// A list with the cursor mark.
pub(super) fn list<'a>(items: Vec<ListItem<'a>>, block: Block<'a>) -> List<'a> {
    List::new(items)
        .block(block)
        .highlight_style(Style::default().add_modifier(Modifier::BOLD))
        .highlight_symbol(MARK)
}

/// The count of items from `first` that fit in `rows` screen rows: one page.
pub(super) fn page(heights: &[usize], first: usize, rows: usize) -> usize {
    let mut used = 0;
    heights
        .iter()
        .skip(first)
        .take_while(|height| {
            used += **height;
            used <= rows
        })
        .count()
        .max(1)
}

impl Model {
    /// The title and the lines of the view in `panel`; the Messages view has its own draw.
    pub(super) fn pane_rows(&self) -> Rows {
        let model = self;
        let now = model.data["broker_time"].as_i64().unwrap_or(0);
        let (title, items) = match model.panel {
            1 => {
                let leases: Vec<_> = model.data["leases"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|lease| {
                        lease["expires_ms"]
                            .as_i64()
                            .is_some_and(|expiry| expiry > now)
                    })
                    .filter(|lease| !model.filter_agent || lease["holder"] == model.agent_filter)
                    .filter(|lease| {
                        model.role == 0
                            || model.data["agents"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .any(|a| {
                                    a["agent_id"] == lease["holder"]
                                        && a["role"] == ROLES[model.role]
                                })
                    })
                    .filter(|lease| model.matches(lease))
                    .collect();
                let mut items: Vec<_> = model
                    .grouped(&leases)
                    .into_iter()
                    .map(|(lease, grouped)| {
                        Item::new(
                            field(lease, "key"),
                            model.lease_panel_line(lease, grouped, now),
                        )
                    })
                    .collect();
                for queue in model.data["queue"]["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|q| model.matches(q))
                {
                    // A merge entry says which queued PR it waits for (#186) and its review state (#185).
                    items.push(Item::new(
                        format!("queue {} {}", queue["kind"], queue["pr"]),
                        Line::styled(
                            safe(&extras::queue_text(queue)),
                            Style::default().fg(Color::Cyan),
                        ),
                    ));
                }
                (format!("Leases ({}) and queue", leases.len()), items)
            }
            2 => (
                "Traffic".into(),
                super::traffic::traffic_lines(model)
                    .into_iter()
                    .filter(|line| {
                        model.search.is_empty()
                            || line.to_lowercase().contains(&model.search.to_lowercase())
                    })
                    .map(|line| {
                        // The counts change; the name before them stays.
                        let name = line.split('|').next().unwrap_or("").to_owned();
                        Item::new(name, Line::from(line))
                    })
                    .collect(),
            ),
            super::audit::PANEL => {
                let (title, lines) = model.audit_lines();
                let items = lines.into_iter().map(|line| {
                    let key = line.to_string();
                    Item::new(key, line)
                });
                (title, items.collect())
            }
            _ => (
                "Connections".into(),
                model.data["activity"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|a| {
                        model.matches(a)
                            && (!model.filter_agent || a["agent"] == model.agent_filter)
                    })
                    .map(|a| {
                        let line = safe(&format!(
                            "{} {} {}",
                            extras::local_time(a["ts"].as_str().unwrap_or("")),
                            field(a, "agent"),
                            field(a, "event")
                        ));
                        match a["seq"].as_u64() {
                            Some(seq) => Item::new(seq.to_string(), Line::from(line)),
                            None => Item::text(line),
                        }
                    })
                    .collect(),
            ),
        };
        Rows { title, items }
    }
}

/// Draw the view pane: the selected view, or the detail of the message under the cursor.
pub(super) fn draw(frame: &mut Frame, model: &Model, area: Rect) {
    // At least 1: a very small terminal gives no row, and the window maths needs one.
    let height = usize::from(area.height.saturating_sub(2)).max(1);
    model.cursor.view_page.set(height);
    if model.panel == 0 {
        messages(frame, model, area, height);
        return;
    }
    let rows = model.pane_rows();
    let at = rows.at(model.cursor.line.as_ref());
    let width = usize::from(area.width.saturating_sub(2)).saturating_sub(MARK.len());
    // Only the audit lines wrap: a reason can be long.
    let lines: Vec<Vec<Line>> = rows
        .items
        .into_iter()
        .map(|item| {
            if model.panel == super::audit::PANEL {
                help::wrap(&item.line.to_string(), width)
                    .into_iter()
                    .take(height)
                    .map(Line::from)
                    .collect()
            } else {
                vec![item.line]
            }
        })
        .collect();
    let heights: Vec<usize> = lines.iter().map(Vec::len).collect();
    let mut state = ListState::default()
        .with_offset(model.cursor.top_line.get())
        .with_selected((!heights.is_empty()).then_some(at));
    let items = lines.into_iter().map(ListItem::new).collect();
    let block = block(model, Focus::View, rows.title);
    frame.render_stateful_widget(list(items, block), area, &mut state);
    model.cursor.top_line.set(state.offset());
    model
        .cursor
        .view_page
        .set(page(&heights, state.offset(), height));
}

fn messages(frame: &mut Frame, model: &Model, area: Rect, height: usize) {
    let visible = model.visible();
    let seqs: Vec<u64> = visible
        .iter()
        .map(|m| message::seq_of(m).unwrap_or(0))
        .collect();
    let at = model.message_at(&seqs);
    let new = match model.new_messages() {
        0 => String::new(),
        n => format!(" | {n} new | End"),
    };
    if model.expanded {
        let text = visible
            .get(at)
            .and_then(|value| serde_json::to_string_pretty(value).ok())
            .unwrap_or_else(|| "No message selected.".into());
        let lines: Vec<Line> = text
            .lines()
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
            .collect();
        let title = format!("Message JSON{new} | Esc closes");
        let panel = Paragraph::new(lines).block(block(model, Focus::View, title));
        frame.render_widget(panel.wrap(Wrap { trim: false }), area);
        return;
    }
    let title = format!(
        "Messages ({}){new} | Enter JSON{}",
        visible.len(),
        if model.me_unknown {
            " | own id unknown"
        } else {
            ""
        }
    );
    // The first line stays while the cursor is on the screen, so new messages do not move it.
    let newest_page = visible.len().saturating_sub(height);
    let top = if model.cursor.message.is_none() {
        newest_page
    } else {
        let top = model.cursor.top_seq.get();
        seqs.iter()
            .position(|seq| *seq >= top)
            .unwrap_or(newest_page)
            .clamp((at + 1).saturating_sub(height), at)
            .min(newest_page)
    };
    model
        .cursor
        .top_seq
        .set(seqs.get(top).copied().unwrap_or(0));
    let items: Vec<ListItem> = visible
        .iter()
        .skip(top)
        .take(height)
        .map(|m| ListItem::new(feed::line(model, m)))
        .collect();
    let mut state =
        ListState::default().with_selected((!items.is_empty()).then(|| at.saturating_sub(top)));
    let block = block(model, Focus::View, title);
    frame.render_stateful_widget(list(items, block), area, &mut state);
}
