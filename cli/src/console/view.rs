//! The screen of the console: header, panes by width class and footer; Ratatui layout and widgets, public Ratatui documentation and docs/console.md.
use super::{
    arrange::Section,
    colour,
    cursor::Focus,
    detail, fleet,
    layout::{self, Class},
    model::{Mode, Model},
    pane,
};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    widgets::Paragraph,
    Frame,
};
use serde_json::Value;

pub(super) fn safe(value: &str) -> String {
    value
        .chars()
        .filter(|&c| !c.is_control() && !crate::shown::is_hidden(c))
        .collect()
}
pub(super) fn field(value: &Value, key: &str) -> String {
    value[key]
        .as_str()
        .map(safe)
        .unwrap_or_else(|| value[key].to_string())
}
pub(super) fn draw(frame: &mut Frame, model: &Model) {
    panels(frame, model);
    // Issue #299: one place removes the colour of every panel for NO_COLOR.
    if !model.colour {
        colour::strip(frame.buffer_mut());
    }
}
fn panels(frame: &mut Frame, model: &Model) {
    model.links.borrow_mut().clear();
    let (class, notice) = model.arrange.shape(frame.area());
    model.size.set(class);
    if class == Class::TooSmall {
        frame.render_widget(Paragraph::new(layout::TOO_SMALL), frame.area());
        return;
    }
    let footer = model.status_lines(frame.area().width, frame.area().height);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(u16::from(class == Class::Narrow)),
            Constraint::Length(u16::from(notice.is_some())),
            Constraint::Min(0),
            Constraint::Length(u16::try_from(footer.len()).unwrap_or(1)),
        ])
        .split(frame.area());
    if class == Class::Narrow {
        frame.render_widget(Paragraph::new(layout::tabs(model)), rows[1]);
    }
    // Issue #321: one line says that the chosen layout does not fit.
    if let Some(notice) = notice {
        frame.render_widget(Paragraph::new(notice), rows[2]);
    }
    let body = rows[3];
    panes(frame, model, class, body);
    // After the panes: the bell counts what this draw does not show.
    frame.render_widget(
        Paragraph::new(layout::header(model, rows[0].width)),
        rows[0],
    );
    frame.render_widget(Paragraph::new(footer), rows[4]);
    // Issue #311: the help is over the panes only, so the footer stays visible.
    if model.help {
        super::help::draw(frame, model, body);
    }
    // Issue #300: the send modal is over the view and leaves the footer.
    super::send_modal::draw(frame, model, rows[0].union(body));
    super::actions::draw_copy(frame, model, rows[0].union(body));
    // A link must not be written over a box that covers its cells.
    if model.help || model.copy_text.is_some() || model.mode != Mode::Browse {
        model.links.borrow_mut().clear();
    }
}

/// A pane of a layout with more than one pane on the screen.
#[derive(Clone, Copy)]
enum Part {
    Fleet,
    View,
    Detail,
}

/// The panes of one layout (#310, #321). A hidden section gives its space to the others.
fn panes(frame: &mut Frame, model: &Model, class: Class, area: Rect) {
    let fleet = !model.arrange.hidden(Section::Fleet);
    let view = !model.arrange.hidden(Section::View);
    let detail = class.detail_area();
    // The share of each pane when all show.
    let (shares, direction) = match class {
        Class::Wide => ([28, 44, 28], Direction::Horizontal),
        Class::Stacked { detail: true } => ([30, 40, 30], Direction::Vertical),
        Class::Stacked { detail: false } => ([40, 60, 0], Direction::Vertical),
        Class::Normal => ([45, 55, 0], Direction::Horizontal),
        Class::TooSmall => return,
        Class::Narrow | Class::Zoom => return one_pane(frame, model, area),
    };
    let parts: Vec<(Part, u32)> = [
        (Part::Fleet, fleet),
        (Part::View, view),
        (Part::Detail, detail),
    ]
    .into_iter()
    .zip(shares)
    .filter(|((_, shown), _)| *shown)
    .map(|((part, _), share)| (part, share))
    .collect();
    let total: u32 = parts.iter().map(|(_, share)| share).sum();
    let areas = Layout::default()
        .direction(direction)
        .constraints(parts.iter().map(|(_, share)| {
            if total == 100 {
                Constraint::Percentage(u16::try_from(*share).unwrap_or(100))
            } else {
                Constraint::Ratio(*share, total.max(1))
            }
        }))
        .split(area);
    for ((part, _), area) in parts.iter().zip(areas.iter()) {
        match part {
            // With no view pane and no detail area, the agent detail takes the place of Fleet.
            Part::Fleet if model.profile && !view && !detail => {
                detail::agent(frame, model, *area, Focus::Fleet)
            }
            Part::Fleet => fleet::draw(frame, model, *area),
            Part::View if model.profile && !detail => {
                detail::agent(frame, model, *area, Focus::View)
            }
            Part::View => pane::draw(frame, model, *area),
            // Issue #312: an opened detail is in its own area, so the view stays.
            Part::Detail => detail::column(frame, model, *area),
        }
    }
}

/// A narrow terminal or a zoom: only the focused pane.
fn one_pane(frame: &mut Frame, model: &Model, area: Rect) {
    match model.cursor.focus {
        Focus::View => pane::draw(frame, model, area),
        Focus::Fleet if model.profile => detail::agent(frame, model, area, Focus::Fleet),
        Focus::Fleet => fleet::draw(frame, model, area),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renders_with_test_backend_and_removes_terminal_control_characters() {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        terminal
            .draw(|frame| draw(frame, &Model::new("example/repo")))
            .unwrap();
        assert_eq!(safe("text\u{1b}[2J\n"), "text[2J");
    }
}
