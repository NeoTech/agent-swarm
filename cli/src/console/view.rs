//! Console panels using Ratatui layout and widgets; public Ratatui documentation and docs/console.md.
use super::model::{Mode, Model};
use ratatui::{
    layout::{Constraint, Direction, Layout},
    style::{Color, Style},
    text::Line,
    widgets::{Block, List, ListItem, ListState, Paragraph, Wrap},
    Frame,
};
use serde_json::Value;

/// Strip terminal controls even when a remote message contains escape sequences.
fn safe(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).collect()
}
fn field(value: &Value, key: &str) -> String {
    value[key]
        .as_str()
        .map(safe)
        .unwrap_or_else(|| value[key].to_string())
}

pub(super) fn draw(frame: &mut Frame, model: &Model) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(6),
            Constraint::Length(5),
            Constraint::Length(3),
        ])
        .split(frame.area());
    let broker = &model.data["broker"];
    let counters = &model.data["metrics"]["counters"];
    let header = format!("{} | broker {} {} deployed {}\nmessages/hour {} | streams {} | requests/errors/rate limits in traffic panel", model.channel, field(broker,"version"), field(broker,"commit"), field(broker,"deployed_at"), counters["messages.accepted"]["hour"], model.data["metrics"]["gauges"]["open_streams"]);
    frame.render_widget(
        Paragraph::new(header).block(Block::bordered().title("coor console")),
        rows[0],
    );
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(30), Constraint::Percentage(70)])
        .split(rows[1]);
    let agents: Vec<ListItem> = model
        .agents()
        .iter()
        .map(|a| {
            ListItem::new(format!(
                "{} ({})\n  {} streams | {}{} unread\n  last {}",
                safe(
                    a["display_name"]
                        .as_str()
                        .unwrap_or_else(|| a["agent_id"].as_str().unwrap_or(""))
                ),
                field(a, "role"),
                a["streams"],
                a["unread"],
                if a["unread_more"] == true { "+" } else { "" },
                field(a, "last_seen")
            ))
        })
        .collect();
    let mut selection =
        ListState::default().with_selected((!agents.is_empty()).then_some(model.selected));
    frame.render_stateful_widget(
        List::new(agents)
            .block(Block::bordered().title("Fleet: Up/Down | s services"))
            .highlight_style(Style::default().fg(Color::Cyan))
            .highlight_symbol("> "),
        columns[0],
        &mut selection,
    );
    let panels = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(3)])
        .split(columns[1]);
    let agent = model.agent();
    let selected = model
        .agents()
        .get(model.selected)
        .copied()
        .cloned()
        .unwrap_or_default();
    frame.render_widget(
        Paragraph::new(format!(
            "Agent {agent} | delivered through {} | read through {}",
            selected["delivered_through"], selected["read_through"]
        ))
        .block(Block::bordered().title("Agent inspection")),
        panels[0],
    );
    let (title, mut lines) = match model.panel {
        1 => ("Leases and queue".to_owned(), state_lines(model)),
        2 => (
            "Traffic: current UTC hour and lifetime totals".to_owned(),
            traffic_lines(model),
        ),
        3 => (
            "Connect and disconnect events (last 100)".to_owned(),
            model.data["activity"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|a| !model.filter_agent || a["agent"] == agent)
                .map(|a| format!("{} {} {}", a["ts"], field(a, "agent"), field(a, "event")))
                .collect(),
        ),
        _ => {
            let height = usize::from(panels[1].height.saturating_sub(2));
            let width = usize::from(panels[1].width.saturating_sub(2));
            let lines = model
                .visible()
                .iter()
                .rev()
                .skip(usize::from(model.scroll))
                .take(height)
                .rev()
                .map(|m| {
                    let operator = m["operator"]["login"]
                        .as_str()
                        .map(|l| format!(" [operator {}]", safe(l)))
                        .unwrap_or_default();
                    format!(
                        "#{} {} {} -> {}{}: {}",
                        m["seq"],
                        field(m, "kind"),
                        safe(&model.display(m["from"].as_str().unwrap_or(""))),
                        safe(&model.display(m["to"].as_str().unwrap_or(""))),
                        operator,
                        field(m, "body")
                    )
                    .chars()
                    .take(width)
                    .collect()
                })
                .collect();
            (
                format!(
                    "Timeline: {} | {} | search {}",
                    if model.filter_agent { agent } else { "fleet" },
                    ["all", "msg", "lease", "event"][model.kind],
                    safe(&model.search)
                ),
                lines,
            )
        }
    };
    if model.panel != 0 {
        lines = lines.into_iter().skip(usize::from(model.scroll)).collect();
    }
    frame.render_widget(
        Paragraph::new(lines.into_iter().map(Line::from).collect::<Vec<_>>())
            .wrap(Wrap { trim: false })
            .block(Block::bordered().title(title)),
        panels[1],
    );
    let mode = match model.mode {
        Mode::Target => "Edit address",
        Mode::Compose => "Edit message",
        Mode::Confirm => "Confirm fleet broadcast (y)",
        Mode::Sending => "Sending",
        Mode::Search => "Search timeline",
        Mode::Browse => "Send: m agent/group, b fleet",
    };
    let compose = format!("To: {} | Tab changes field; Enter sends; Esc returns\n{}\nEach channel reader can read each message. Addressing is not access control.", safe(&model.target), safe(&model.body));
    frame.render_widget(
        Paragraph::new(compose).block(Block::bordered().title(mode)),
        rows[2],
    );
    frame.render_widget(Paragraph::new(format!("{}\nq quit | v view | Space agent filter | f kind | / search | PgUp/PgDn scroll | last 1000 messages", safe(&model.status))).block(Block::bordered()), rows[3]);
}

fn state_lines(model: &Model) -> Vec<String> {
    let now = model.data["broker_time"].as_i64().unwrap_or(0);
    let mut lines =
        vec!["Times use the broker clock. Expiry is in seconds from this snapshot.".into()];
    for lease in model.data["leases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|l| l["holder"] == model.agent())
    {
        let age = now
            .saturating_sub(lease["taken_ms"].as_i64().unwrap_or(now))
            .max(0)
            / 1000;
        let left = lease["expires_ms"]
            .as_i64()
            .unwrap_or(now)
            .saturating_sub(now)
            .max(0)
            / 1000;
        lines.push(format!(
            "Lease {} ({}) | age {age}s | expires in {left}s | modules {}",
            field(lease, "key"),
            field(lease, "kind"),
            field(lease, "modules")
        ));
    }
    for q in model.data["queue"]["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|q| q["agent"] == model.agent())
    {
        let age = now
            .saturating_sub(q["enqueued_at"].as_i64().unwrap_or(now))
            .max(0)
            / 1000;
        let expiry = q["expires_at"]
            .as_i64()
            .or_else(|| q["reserved_until"].as_i64())
            .map(|e| format!("{}s", e.saturating_sub(now).max(0) / 1000))
            .unwrap_or_else(|| "waiting".into());
        lines.push(format!(
            "Queue {} PR {} {} | age {age}s | expires in {expiry}",
            field(q, "kind"),
            q["pr"],
            field(q, "state")
        ));
    }
    if lines.len() == 1 {
        lines.push("No open lease or queue slot for this agent.".into());
    }
    lines
}
fn traffic_lines(model: &Model) -> Vec<String> {
    let mut lines = vec![format!(
        "Open streams {} | connected agents {}",
        model.data["metrics"]["gauges"]["open_streams"],
        model.data["metrics"]["gauges"]["connected_agents"]
    )];
    for (name, data) in [
        ("channel", &model.data["metrics"]),
        ("unattributed HTTP", &model.data["http"]),
    ] {
        lines.push(format!(
            "{name} | hour starts {}",
            field(data, "hour_start")
        ));
        if let Some(counters) = data["counters"].as_object() {
            for (key, value) in counters {
                lines.push(format!(
                    "{} | hour {} | total {}",
                    safe(key),
                    value["hour"],
                    value["total"]
                ));
            }
        }
    }
    lines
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
