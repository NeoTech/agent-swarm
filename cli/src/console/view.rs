//! Console panels using Ratatui layout and widgets; public Ratatui documentation and docs/console.md.
use super::{
    colour,
    cursor::Focus,
    extras, live,
    model::{Mode, Model, ROLES},
    pane, status,
};
use ratatui::{
    layout::{Constraint, Direction, Layout},
    text::{Line, Span},
    widgets::{Block, ListItem, ListState, Paragraph},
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
fn held<'a>(model: &'a Model, id: &str) -> Vec<&'a Value> {
    let now = model.data["broker_time"].as_i64().unwrap_or(0);
    model.data["leases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|lease| {
            lease["holder"] == id
                && lease["expires_ms"]
                    .as_i64()
                    .is_some_and(|expiry| expiry > now)
        })
        .collect()
}
pub(super) fn draw(frame: &mut Frame, model: &Model) {
    panels(frame, model);
    // Issue #299: one place removes the colour of every panel for NO_COLOR.
    if !model.colour {
        colour::strip(frame.buffer_mut());
    }
}
fn panels(frame: &mut Frame, model: &Model) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4),
            Constraint::Min(6),
            Constraint::Length(5),
            Constraint::Length(4),
        ])
        .split(frame.area());
    let broker = if model.health.is_null() {
        &model.data["broker"]
    } else {
        &model.health
    };
    let update = if crate::install::version::is_newer(
        broker["version"].as_str().unwrap_or(""),
        crate::VERSION,
    ) == Some(true)
    {
        " | run `coor self-update`"
    } else {
        ""
    };
    frame.render_widget(
        Paragraph::new(
            format!(
                "{} | broker {} {}{}\nSearch: {} | role {} | doing {} | agent {}",
                model.channel,
                field(broker, "version"),
                field(broker, "commit"),
                update,
                model.search,
                ROLES[model.role],
                super::doing::FILTERS[model.doing.filter],
                if model.filter_agent {
                    if model.agent_filter.is_empty() {
                        model.agent()
                    } else {
                        &model.agent_filter
                    }
                } else {
                    "all"
                }
            )
            .lines()
            .map(|line| Line::from(safe(line)))
            .collect::<Vec<_>>(),
        )
        .block(Block::bordered().title("coor console")),
        rows[0],
    );
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
        .split(rows[1]);
    let now = model.data["broker_time"].as_i64().unwrap_or(0);
    let agents: Vec<Vec<Line>> = model
        .agents()
        .iter()
        .map(|agent| {
            let id = agent["agent_id"].as_str().unwrap_or("");
            // Issue #238: the alias and the agent id, the live state, and a warning for a shared name.
            let name = model.display(id);
            let name = if name == id {
                name
            } else {
                format!("{name} [{id}]")
            };
            let state = live::state(agent);
            let bar = if state.is_some() { " | " } else { "" };
            let state = state.unwrap_or_default();
            let shared = match agent["streams"].as_u64() {
                Some(n) if n > 1 => format!(" | {n} sessions use this name"),
                _ => String::new(),
            };
            let mut lines = vec![
                Line::from(safe(&format!("{name} ({})", field(agent, "role")))),
                Line::from(extras::seen(agent["last_seen"].as_str().unwrap_or(""), now)),
                Line::from(vec![
                    Span::styled(state, colour::state_style(state)),
                    Span::raw(format!(
                        "{bar}{} streams | {}{} unread{shared}",
                        agent["streams"],
                        agent["unread"],
                        if agent["unread_more"] == true {
                            "+"
                        } else {
                            ""
                        }
                    )),
                ]),
                super::doing::line(&model.doing_items(id)),
            ];
            // Issue #265: the last preflight result is under Last seen, as in the web Fleet.
            if let Some(line) = super::preflight_view::line(agent, now) {
                lines.insert(2, line);
            }
            // Issue #275: an outdated client gets the update mark of the web Fleet.
            if let Some(line) = super::version_view::line(agent, &model.data["broker"]) {
                lines.insert(1, line);
            }
            lines.extend(status::lines(agent, now));
            // Issue #293: a PR lease shows as pr:N and follows the issue lease it references.
            for (lease, grouped) in model.grouped(&held(model, id)) {
                let mark = if grouped { "↳ " } else { "" };
                lines.push(model.lease_line(
                    format!("{mark}{}", model.lease_text(lease, now)),
                    lease,
                    extras::lease_color(lease, now),
                ));
            }
            lines
        })
        .collect();
    let heights: Vec<usize> = agents.iter().map(Vec::len).collect();
    let count = agents.len();
    let mut selection = ListState::default().with_selected((count > 0).then_some(model.selected));
    // Issue #238: gone agents are folded into a count; g shows them.
    let gone = match (model.show_gone, model.gone_count()) {
        (true, _) => " | g hides gone".to_owned(),
        (false, 0) => String::new(),
        (false, n) => format!(" | {n} gone, 14 days: g"),
    };
    // Issue #264: the Churning box is above the fleet when a lease churns.
    let fleet_area = super::churn::draw_box(frame, model, columns[0]);
    let title = format!("Fleet ({count}){gone} | s services | R retired");
    let block = pane::block(model, Focus::Fleet, title);
    let items = agents.into_iter().map(ListItem::new).collect();
    frame.render_stateful_widget(pane::list(items, block), fleet_area, &mut selection);
    model.cursor.fleet_page.set(pane::page(
        &heights,
        selection.offset(),
        usize::from(fleet_area.height.saturating_sub(2)),
    ));
    pane::draw(frame, model, columns[1]);
    let title = match model.mode {
        Mode::Target => "To picker: Up/Down | Tab body | F2 template",
        Mode::Compose => "Message | F2 template | Enter send",
        Mode::Confirm => "Broadcast: y confirms",
        Mode::Sending => "Sending",
        Mode::Search => "Search whole screen",
        Mode::Quit => "Quit: q keeps the draft and quits | Esc returns",
        Mode::Browse => {
            if model.can_send {
                "Send: m agent | b all"
            } else {
                "Viewer: sending disabled"
            }
        }
    };
    let label = model
        .targets()
        .into_iter()
        .find(|(id, _)| id == &model.target)
        .map(|(_, label)| label)
        .unwrap_or_default();
    frame.render_widget(
        Paragraph::new(
            safe(&format!(
                "To: {} ({}) | Tab field | Enter send | Esc return",
                model.target, label
            )) + "\n"
                + &safe(&model.body)
                + "\nEach channel reader can read each message. Addressing is not access control.",
        )
        .block(Block::bordered().title(title)),
        rows[2],
    );
    model.draw_status(frame, rows[3]);
    // Issue #311: the help is over the panes only, so the status line stays visible.
    if model.help {
        super::help::draw(frame, model, rows[1]);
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
