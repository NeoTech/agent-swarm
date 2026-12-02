//! The live-state rule of every console agent list (issue #238); broker fields from docs/console.md.
use super::model::Model;
use serde_json::Value;

/// The live state of an agent. An older broker sends only `connected`; no field means unknown.
pub(super) fn state(agent: &Value) -> Option<&'static str> {
    match agent["live_state"].as_str() {
        Some("live") => Some("live"),
        Some("idle") => Some("idle"),
        Some("gone") => Some("gone"),
        _ => agent["connected"]
            .as_bool()
            .map(|open| if open { "live" } else { "gone" }),
    }
}

impl Model {
    fn holds_lease(&self, id: &str) -> bool {
        let now = self.data["broker_time"].as_i64().unwrap_or(0);
        self.data["leases"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|lease| {
                lease["holder"] == id && lease["expires_ms"].as_i64().is_some_and(|end| end > now)
            })
    }
    /// Issue #150: an agent whose tokens are all revoked or expired is hidden until R shows it (#162).
    fn unretired(&self, agent: &Value) -> bool {
        self.show_retired || agent["token_state"] != "ended"
    }
    /// A gone agent is hidden until g shows it, unless it holds a live lease.
    fn gone_hidden(&self, agent: &Value) -> bool {
        self.unretired(agent)
            && state(agent) == Some("gone")
            && !self.holds_lease(agent["agent_id"].as_str().unwrap_or(""))
    }
    /// The one rule of the fleet list and the To picker.
    pub(super) fn listed(&self, agent: &Value) -> bool {
        self.unretired(agent) && (self.show_gone || !self.gone_hidden(agent))
    }
    /// The number of gone agents that the rule hides, for the fleet title.
    pub(super) fn gone_count(&self) -> usize {
        self.data["agents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|agent| self.gone_hidden(agent))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{model::Model, view};
    use ratatui::{backend::TestBackend, Terminal};

    fn screen(model: &Model) -> String {
        let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
        terminal.draw(|frame| view::draw(frame, model)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        buffer.content.iter().map(|cell| cell.symbol()).collect()
    }

    #[test]
    fn the_fleet_shows_state_alias_shared_names_and_the_gone_count() {
        let mut m = Model::new("example/repo");
        m.snapshot(serde_json::json!({"agents":[
                {"agent_id":"gh-7","role":"worker","live_state":"live","streams":2,"unread":0},
                {"agent_id":"quiet","role":"worker","live_state":"idle","streams":1,"unread":0},
                {"agent_id":"a","role":"worker","live_state":"gone","streams":0},
                {"agent_id":"b","role":"worker","live_state":"gone","streams":0}
            ],"aliases":[{"agent_id":"gh-7","name":"Pilot"}],"last_seq":0,"messages":[]}))
            .unwrap();
        let text = screen(&m);
        assert!(text.contains("Fleet (2) | 2 gone, 14 days: g"), "{text}");
        assert!(text.contains("Pilot [gh-7] (worker)"), "{text}");
        assert!(
            text.contains("live | 2 streams | 0 unread | 2 sessions use this name"),
            "{text}"
        );
        assert!(text.contains("idle | 1 streams | 0 unread"), "{text}");
        m.key(crossterm::event::KeyCode::Char('g')).unwrap();
        let text = screen(&m);
        assert!(text.contains("Fleet (4) | g hides gone"), "{text}");
        assert!(text.contains("gone | 0 streams"), "{text}");
    }
}
