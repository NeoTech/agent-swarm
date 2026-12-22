//! Fleet update mark of issue #275 using Ratatui styled lines; the rules are in crate::version_mark.
use crate::version_mark::{held, mark, target, Tone};
use ratatui::{
    style::{Color, Style},
    text::Line,
};
use serde_json::Value;

/// The update line of one agent, or `None` when the client is current, dev or unknown (as in the web Fleet).
pub(super) fn line(agent: &Value, broker: &Value) -> Option<Line<'static>> {
    let state = mark(agent["client_version"].as_str(), target(broker));
    let color = match state.tone {
        Tone::None => return None,
        Tone::Amber => Color::Yellow,
        Tone::Red => Color::Red,
    };
    // Issue #532: for an agent that a pin holds back, an update does not help.
    let todo = match held(agent["pinned_version"].as_str(), target(broker)) {
        Some(pin) => format!("{pin} | raise `pinned_version` to update"),
        None => " | run `coor self-update`".into(),
    };
    let text = super::view::safe(&format!("{}{todo}", state.label));
    Some(Line::styled(text, Style::default().fg(color)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_an_outdated_client_gets_a_line() {
        let broker = json!({"version": "0.2.1", "latest_release": "0.2.1"});
        let old = line(&json!({"client_version": "0.2.0"}), &broker).unwrap();
        assert_eq!(old.style.fg, Some(Color::Yellow));
        assert!(old.to_string().starts_with("update: v0.2.0 → v0.2.1"));
        assert!(old.to_string().ends_with("| run `coor self-update`"));
        let pinned = json!({"client_version": "0.2.0", "pinned_version": "0.2.0"});
        let pinned = line(&pinned, &broker).unwrap().to_string();
        assert!(
            pinned.contains("v0.2.1 (pinned at v0.2.0) | raise"),
            "{pinned}"
        );
        let red = line(&json!({"client_version": "0.1.9"}), &broker).unwrap();
        assert_eq!(red.style.fg, Some(Color::Red));
        for agent in [
            json!({"client_version": "0.2.1"}),
            json!({}),
            json!({"client_version": "0.3.0-dev.1"}),
        ] {
            assert!(line(&agent, &broker).is_none());
        }
    }
}
