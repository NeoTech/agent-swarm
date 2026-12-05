//! The screen of the console: header, panes by width class and footer; Ratatui layout and widgets, public Ratatui documentation and docs/console.md.
use super::{
    colour,
    cursor::Focus,
    detail, fleet,
    layout::{self, Class},
    model::Model,
    pane,
};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    widgets::Paragraph,
    Frame,
};
use serde_json::Value;

pub(super) fn safe(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).collect()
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
    let class = Class::of(frame.area());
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
            Constraint::Min(0),
            Constraint::Length(u16::try_from(footer.len()).unwrap_or(1)),
        ])
        .split(frame.area());
    frame.render_widget(
        Paragraph::new(layout::header(model, rows[0].width)),
        rows[0],
    );
    if class == Class::Narrow {
        frame.render_widget(Paragraph::new(layout::tabs(model)), rows[1]);
    }
    panes(frame, model, class, rows[2]);
    frame.render_widget(Paragraph::new(footer), rows[3]);
    // Issue #311: the help is over the panes only, so the footer stays visible.
    if model.help {
        super::help::draw(frame, model, rows[2]);
    }
    // Issue #300: the send modal is over the view and leaves the footer.
    super::send_modal::draw(frame, model, rows[0].union(rows[2]));
}
/// The panes of one width class (#310).
fn panes(frame: &mut Frame, model: &Model, class: Class, area: Rect) {
    let split = |widths: &[u16]| {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints(widths.iter().map(|width| Constraint::Percentage(*width)))
            .split(area)
    };
    match class {
        Class::TooSmall => {}
        Class::Narrow if model.cursor.focus == Focus::View => pane::draw(frame, model, area),
        Class::Narrow if model.profile => detail::agent(frame, model, area, Focus::Fleet),
        Class::Narrow => fleet::draw(frame, model, area),
        Class::Normal | Class::Wide => {
            let columns = if class == Class::Wide {
                split(&[28, 44, 28])
            } else {
                split(&[45, 55])
            };
            fleet::draw(frame, model, columns[0]);
            if model.profile {
                // The agent shows once: its detail also takes the third column.
                let rest = columns[1..]
                    .iter()
                    .fold(columns[1], |all, column| all.union(*column));
                detail::agent(frame, model, rest, Focus::View);
            } else {
                pane::draw(frame, model, columns[1]);
                if class == Class::Wide {
                    detail::column(frame, model, columns[2]);
                }
            }
        }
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
