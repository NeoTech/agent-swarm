//! The agent status lines of the TUI Fleet list (NeoTech/agent-swarm#268): the same text as the web console for each case of schema/agent-status-cases.json; Jiff and Ratatui public APIs.
use super::view::safe;
use jiff::{tz::TimeZone, Timestamp};
use ratatui::{
    style::{Color, Modifier, Style},
    text::Line,
};
use serde_json::Value;

pub(super) fn label(state: &str) -> Option<&'static str> {
    Some(match state {
        "session" => "in session",
        "sleeping" => "sleeping",
        "limited" => "usage limit",
        "stopped" => "stopped",
        "waiting" => "waiting",
        "ready" => "ready",
        _ => return None,
    })
}

fn millis(value: &Value) -> Option<i64> {
    value
        .as_str()?
        .parse::<Timestamp>()
        .ok()
        .map(|t| t.as_millisecond())
}

/// Issue #387: `stalled 34m: ` for a watched session without progress; the age counts from `progress_at` by the broker time.
fn stalled_prefix(status: &Value, now: i64) -> String {
    match (status["stalled"] == true, millis(&status["progress_at"])) {
        (true, Some(progress)) => {
            let minutes = (now - progress).max(0) / 60_000;
            if minutes < 60 {
                format!("stalled {minutes}m: ")
            } else {
                format!("stalled {}h {}m: ", minutes / 60, minutes % 60)
            }
        }
        _ => String::new(),
    }
}

fn age(ms: i64) -> String {
    let minutes = ms.max(0) / 60_000;
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        format!("{} h {} min", minutes / 60, minutes % 60)
    }
}

/// The status line and the result line of one agent status; empty texts for no status.
pub(super) fn texts(
    status: &Value,
    now: i64,
    clock: &dyn Fn(i64, i64) -> String,
) -> (String, String) {
    let line = match (
        status["state"].as_str().and_then(label),
        millis(&status["since"]),
    ) {
        (Some(label), Some(since)) => {
            let note = match status["text"].as_str() {
                Some(text) if !text.is_empty() => format!(": {text}"),
                _ => String::new(),
            };
            let time = match millis(&status["until"]) {
                Some(until) => format!(" until {}", clock(until, now)),
                None => format!(" since {}", clock(since, now)),
            };
            let stale = if status["stale"] == true {
                "stale: "
            } else {
                ""
            };
            format!(
                "{}{stale}{label}{note}{time} ({})",
                stalled_prefix(status, now),
                age(now - since)
            )
        }
        _ => String::new(),
    };
    let result = match status["last_result"].as_str() {
        Some(text) if !text.is_empty() => format!("last: {text}"),
        _ => String::new(),
    };
    (line, result)
}

/// HH:MM in the time zone of this machine, with the date when the day is not the day of `now`.
fn local_clock(ms: i64, now: i64) -> String {
    let zone = |ms: i64| Timestamp::from_millisecond(ms).map(|t| t.to_zoned(TimeZone::system()));
    match (zone(ms), zone(now)) {
        (Ok(time), Ok(today)) if time.date() != today.date() => {
            time.strftime("%b %d %H:%M").to_string()
        }
        (Ok(time), _) => time.strftime("%H:%M").to_string(),
        (Err(_), _) => "unknown".into(),
    }
}

/// The Fleet lines of an agent status. An agent with no status (an old client) gets no line.
pub(super) fn lines(agent: &Value, now: i64) -> Vec<Line<'static>> {
    let status = &agent["status"];
    let (line, result) = texts(status, now, &local_clock);
    let mut out = Vec::new();
    if !line.is_empty() {
        let style = match (status["stale"] == true, status["state"].as_str()) {
            _ if status["stalled"] == true => {
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
            }
            (true, _) => Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::ITALIC),
            (false, Some("stopped")) => Style::default().fg(Color::Red),
            (false, Some("limited")) => Style::default().fg(Color::Yellow),
            (false, Some("session")) => Style::default().fg(Color::Green),
            _ => Style::default(),
        };
        out.push(Line::styled(safe(&line), style));
    }
    if !result.is_empty() {
        out.push(Line::styled(
            safe(&result),
            Style::default().fg(Color::Gray),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::model::Model;
    use super::*;

    fn shared() -> Value {
        serde_json::from_str(include_str!("../../../schema/agent-status-cases.json")).unwrap()
    }
    /// The test clock of the shared cases: HH:MM in UTC, with MM-DD first on a different day.
    fn utc(ms: i64, now: i64) -> String {
        let text = |ms: i64| Timestamp::from_millisecond(ms).unwrap().to_string();
        let (time, today) = (text(ms), text(now));
        if time[..10] == today[..10] {
            time[11..16].to_owned()
        } else {
            format!("{} {}", &time[5..10], &time[11..16])
        }
    }

    /// The web console tests the same cases (worker/test/web_console_status.test.mjs): one rule for both.
    #[test]
    fn each_shared_status_case_gives_the_same_line_and_result_as_the_web_console() {
        let shared = shared();
        let now = millis(&shared["broker_time"]).unwrap();
        let cases = shared["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 15);
        for case in cases {
            let (line, result) = texts(&case["status"], now, &utc);
            assert_eq!(line, case["line"].as_str().unwrap(), "{case}");
            assert_eq!(result, case["result"].as_str().unwrap(), "{case}");
        }
    }

    #[test]
    fn the_fleet_shows_the_status_under_the_agent_and_nothing_for_an_old_client() {
        let shared = shared();
        let now = millis(&shared["broker_time"]).unwrap();
        let mut m = Model::new("example/repo");
        m.snapshot(serde_json::json!({"agents":[
            {"agent_id":"held","role":"worker","live_state":"live","streams":1,"unread":0,
             "last_seen":shared["broker_time"],"status":shared["cases"][3]["status"]},
            {"agent_id":"old","role":"worker","live_state":"live","streams":1,"unread":0,
             "last_seen":shared["broker_time"],"status":null}
        ],"broker_time":now,"last_seq":0,"messages":[]}))
            .unwrap();
        let text = super::super::layout_tests::agent_detail(&mut m);
        assert!(
            text.contains("stopped: HOLD from coordinator since "),
            "{text}"
        );
        assert!(text.contains(" (18 min)"), "{text}");
        assert!(text.contains("last: RESULT: DONE draft PR #5333"), "{text}");
        assert_eq!(text.matches("last: ").count(), 1, "{text}");
        m.selected = 1;
        let old = super::super::layout_tests::agent_detail(&mut m);
        assert!(!old.contains("last: "), "{old}");
    }
}
