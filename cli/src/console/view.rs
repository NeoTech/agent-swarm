//! Console panels using Ratatui layout and widgets; public Ratatui documentation and docs/console.md.
use super::{
    extras, live,
    model::{Mode, Model, ROLES},
    status,
};
use ratatui::{
    layout::{Constraint, Direction, Layout},
    style::{Color, Style},
    text::Line,
    widgets::{Block, List, ListItem, ListState, Paragraph, Wrap},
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
fn summary(model: &Model, message: &Value) -> String {
    let body = if message["kind"] == "lease" {
        let event = &message["lease"];
        let action = event["op"]
            .as_str()
            .or_else(|| event["action"].as_str())
            .unwrap_or("");
        let verb = match action {
            "take" => "took",
            "release" => "released",
            "expire" => "expired",
            "renew" => "renewed",
            other => other,
        };
        if verb.is_empty() {
            field(message, "body")
        } else {
            // Issue #264: a release shows the reason of its holder.
            format!(
                "{verb} {}{}",
                field(event, "key"),
                super::churn::reason(event)
            )
        }
    } else {
        field(message, "body")
    };
    safe(&format!(
        "{} · {} · {} → {} · {}",
        message["seq"],
        extras::short_time(message["ts"].as_str().unwrap_or("")),
        model.display(message["from"].as_str().unwrap_or("")),
        model.display(message["to"].as_str().unwrap_or("")),
        body
    ))
}
pub(super) fn draw(frame: &mut Frame, model: &Model) {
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
    let agents: Vec<ListItem> = model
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
            let state = live::state(agent)
                .map(|s| format!("{s} | "))
                .unwrap_or_default();
            let shared = match agent["streams"].as_u64() {
                Some(n) if n > 1 => format!(" | {n} sessions use this name"),
                _ => String::new(),
            };
            let mut lines = vec![
                Line::from(safe(&format!("{name} ({})", field(agent, "role")))),
                Line::from(extras::seen(agent["last_seen"].as_str().unwrap_or(""), now)),
                Line::from(format!(
                    "{state}{} streams | {}{} unread{shared}",
                    agent["streams"],
                    agent["unread"],
                    if agent["unread_more"] == true {
                        "+"
                    } else {
                        ""
                    }
                )),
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
            for lease in held(model, id) {
                lines.push(model.lease_line(
                    extras::lease_text(lease, now),
                    lease,
                    extras::lease_color(lease, now),
                ));
            }
            ListItem::new(lines)
        })
        .collect();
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
    frame.render_stateful_widget(
        List::new(agents)
            .block(
                Block::bordered().title(format!("Fleet ({count}){gone} | s services | R retired")),
            )
            .highlight_style(Style::default().add_modifier(ratatui::style::Modifier::BOLD))
            .highlight_symbol("> "),
        fleet_area,
        &mut selection,
    );
    if model.help {
        frame.render_widget(ratatui::widgets::Clear, rows[1]);
        frame.render_widget(
            Paragraph::new(extras::help_text())
                .wrap(Wrap { trim: false })
                .block(Block::bordered().title("Help | ? or Esc closes")),
            rows[1],
        );
        return;
    }
    let (title, lines): (String, Vec<Line>) = if model.expanded && model.panel == 0 {
        let text = model
            .visible()
            .iter()
            .rev()
            .nth(usize::from(model.scroll))
            .and_then(|value| serde_json::to_string_pretty(value).ok())
            .unwrap_or_else(|| "No message selected.".into());
        (
            "Message JSON | Esc closes".into(),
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
                .collect(),
        )
    } else {
        match model.panel {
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
                let mut lines: Vec<_> = leases
                    .iter()
                    .map(|lease| {
                        model.lease_line(
                            format!(
                                "{} | {}",
                                extras::lease_text(lease, now),
                                model.display(lease["holder"].as_str().unwrap_or(""))
                            ),
                            lease,
                            extras::lease_color(lease, now),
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
                    lines.push(Line::from(safe(&extras::queue_text(queue))));
                }
                (format!("Leases ({}) and queue", leases.len()), lines)
            }
            2 => (
                "Traffic".into(),
                super::traffic::traffic_lines(model)
                    .into_iter()
                    .filter(|line| {
                        model.search.is_empty()
                            || line.to_lowercase().contains(&model.search.to_lowercase())
                    })
                    .map(Line::from)
                    .collect(),
            ),
            super::audit::PANEL => model.audit_lines(),
            3 => (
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
                        Line::from(safe(&format!(
                            "{} {} {}",
                            extras::local_time(a["ts"].as_str().unwrap_or("")),
                            field(a, "agent"),
                            field(a, "event")
                        )))
                    })
                    .collect(),
            ),
            _ => {
                let height = usize::from(columns[1].height.saturating_sub(2));
                let visible = model.visible();
                (
                    format!("Messages ({}) | Enter JSON", visible.len()),
                    visible
                        .iter()
                        .rev()
                        .skip(usize::from(model.scroll))
                        .take(height)
                        .rev()
                        .map(|m| Line::from(summary(model, m)))
                        .collect(),
                )
            }
        }
    };
    let lines: Vec<_> = if model.panel != 0 && !model.help {
        lines.into_iter().skip(usize::from(model.scroll)).collect()
    } else {
        lines
    };
    let panel = Paragraph::new(lines).block(Block::bordered().title(title));
    if model.help || model.expanded || model.panel == super::audit::PANEL {
        frame.render_widget(panel.wrap(Wrap { trim: false }), columns[1]);
    } else {
        frame.render_widget(panel, columns[1]);
    }
    let title = match model.mode {
        Mode::Target => "To picker: Up/Down | Tab body | F2 template",
        Mode::Compose => "Message | F2 template | Enter send",
        Mode::Confirm => "Broadcast: y confirms",
        Mode::Sending => "Sending",
        Mode::Search => "Search whole screen",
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
    frame.render_widget(Paragraph::new(format!("{}\n? help | q quit | v view | Space agent | r role | f kind | / search | c clear | PgUp/PgDn",safe(&model.status))).block(Block::bordered()),rows[3]);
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
