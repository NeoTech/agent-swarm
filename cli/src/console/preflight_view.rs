//! The last `coor preflight` result of each agent in the terminal console fleet (NeoTech/agent-swarm#265): the text of worker/src/web_console_preflight.ts from the `preflight` field of the /console snapshot; docs/protocol.md, section 25.
use super::view::safe;
use jiff::Timestamp;
use ratatui::{
    style::{Color, Style},
    text::Line,
};
use serde_json::Value;

/// The age of a time as the web console says it: `just now`, `5 min ago`, `3 hr ago`, `2 days ago`.
fn age(at: &str, now: i64) -> String {
    let Ok(time) = at.parse::<Timestamp>() else {
        return safe(at);
    };
    let delta = now.saturating_sub(time.as_millisecond());
    let minutes = delta.unsigned_abs() / 60_000;
    let span = if minutes < 60 {
        format!("{minutes} min")
    } else if minutes < 1440 {
        format!("{} hr", minutes / 60)
    } else {
        format!("{} days", minutes / 1440)
    };
    if minutes < 1 {
        "just now".into()
    } else if delta < 0 {
        format!("in {span}")
    } else {
        format!("{span} ago")
    }
}

/// The preflight text of an agent, for example `WAIT: no build slot (2 min ago); retry after 600 s`,
/// or `None` when the agent never ran `coor preflight` or the result is not known.
pub(super) fn text(agent: &Value, now: i64) -> Option<String> {
    let status = &agent["preflight"];
    let what = match status["result"].as_str()? {
        "wait" => format!("WAIT: {}", status["reason"].as_str().unwrap_or("unknown")),
        "ready" => format!("READY {}", status["level"].as_str().unwrap_or("full")),
        _ => return None,
    };
    let retry = status["retry"]
        .as_u64()
        .map(|seconds| format!("; retry after {seconds} s"))
        .unwrap_or_default();
    Some(safe(&format!(
        "{what} ({}){retry}",
        age(status["at"].as_str().unwrap_or(""), now)
    )))
}

/// The fleet line of the preflight result. A WAIT is yellow, as the web console shows it in amber.
pub(super) fn line(agent: &Value, now: i64) -> Option<Line<'static>> {
    let text = text(agent, now)?;
    let color = if agent["preflight"]["result"] == "wait" {
        Color::Yellow
    } else {
        Color::DarkGray
    };
    Some(Line::styled(text, Style::default().fg(color)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_798_848_000_000; // 2027-01-02T00:00:00Z

    #[test]
    fn each_result_gives_the_web_console_text() {
        let agent = |status: Value| json!({"agent_id": "one", "preflight": status});
        let wait = agent(
            json!({"result": "wait", "reason": "no build slot", "retry": 600, "at": "2027-01-01T23:58:00Z"}),
        );
        assert_eq!(
            text(&wait, NOW).as_deref(),
            Some("WAIT: no build slot (2 min ago); retry after 600 s")
        );
        let full = agent(json!({"result": "ready", "level": "full", "at": "2027-01-01T21:00:00Z"}));
        assert_eq!(text(&full, NOW).as_deref(), Some("READY full (3 hr ago)"));
        let review =
            agent(json!({"result": "ready", "level": "review-only", "at": "2026-12-30T00:00:00Z"}));
        assert_eq!(
            text(&review, NOW).as_deref(),
            Some("READY review-only (3 days ago)")
        );
        let fresh = agent(
            json!({"result": "wait", "reason": "disk", "retry": null, "at": "2027-01-02T00:00:00Z"}),
        );
        assert_eq!(text(&fresh, NOW).as_deref(), Some("WAIT: disk (just now)"));
        assert_eq!(
            text(&json!({"agent_id": "one"}), NOW),
            None,
            "no preflight run"
        );
        assert_eq!(text(&agent(Value::Null), NOW), None);
        assert_eq!(text(&agent(json!({"result": "maybe"})), NOW), None);
        assert_eq!(line(&wait, NOW).unwrap().style.fg, Some(Color::Yellow));
        assert_eq!(line(&full, NOW).unwrap().style.fg, Some(Color::DarkGray));
    }

    #[test]
    fn the_fleet_shows_the_result_under_last_seen() {
        let mut model = super::super::model::Model::new("example/repo");
        model
            .snapshot(json!({
                "broker_time": NOW, "last_seq": 0, "messages": [], "leases": [],
                "agents": [
                    {"agent_id": "one", "role": "worker", "last_seen": "2027-01-01T23:59:00Z", "streams": 1, "unread": 0,
                     "preflight": {"result": "wait", "reason": "no build slot", "retry": 600, "at": "2027-01-01T23:58:00Z"}},
                    {"agent_id": "two", "role": "worker", "last_seen": "2027-01-01T23:59:00Z", "streams": 1, "unread": 0}
                ]
            }))
            .unwrap();
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
        terminal
            .draw(|frame| super::super::view::draw(frame, &model))
            .unwrap();
        let rows: Vec<String> = terminal
            .backend()
            .buffer()
            .content
            .chunks(160)
            .map(|row| row.iter().map(|cell| cell.symbol()).collect())
            .collect();
        let at = rows
            .iter()
            .position(|row| row.contains("WAIT: no build slot (2 min ago); retry after 600 s"))
            .unwrap_or_else(|| panic!("{}", rows.join("\n")));
        assert!(
            rows[at - 1].contains("min ago)"),
            "under Last seen: {}",
            rows[at - 1]
        );
        assert!(rows[at - 2].contains("one (worker)"));
        assert_eq!(
            rows.iter()
                .filter(|row| row.contains("WAIT:") || row.contains("READY"))
                .count(),
            1
        );
    }

    #[test]
    fn a_reason_with_terminal_control_characters_is_cleaned() {
        let agent = json!({"preflight": {"result": "wait", "reason": "x\u{1b}[2Jy", "at": "bad"}});
        assert_eq!(text(&agent, NOW).as_deref(), Some("WAIT: x[2Jy (bad)"));
    }
}
