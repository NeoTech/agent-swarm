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

/// Issue #150: an agent whose tokens are all revoked or expired is retired.
fn retired(agent: &Value) -> bool {
    agent["token_state"] == "ended"
}

impl Model {
    /// The alias of an agent, or its id; a sub-agent id `base.suffix` shows `alias (suffix)`.
    pub fn display(&self, agent: &str) -> String {
        let aliases = self.data["aliases"].as_array();
        let lookup = |id: &str| {
            aliases
                .and_then(|rows| rows.iter().find(|row| row["agent_id"] == id))
                .and_then(|row| row["name"].as_str())
        };
        if let Some(name) = lookup(agent) {
            return name.to_owned();
        }
        if let Some((base, suffix)) = agent.split_once('.') {
            if let Some(name) = lookup(base) {
                return format!("{name} ({suffix})");
            }
        }
        agent.to_owned()
    }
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
    /// A gone agent that is not retired is hidden until g shows it, unless it holds a live lease.
    /// A retired agent has no live stream, so it is always gone: only R decides on it.
    fn gone_hidden(&self, agent: &Value) -> bool {
        !retired(agent)
            && state(agent) == Some("gone")
            && !self.holds_lease(agent["agent_id"].as_str().unwrap_or(""))
    }
    /// The one rule of the fleet list and the To picker (schema/fleet-list-cases.json).
    /// Issue #150: a retired agent is hidden until R shows it (#162); g does not change it.
    pub(super) fn listed(&self, agent: &Value) -> bool {
        if retired(agent) {
            self.show_retired
        } else {
            self.show_gone || !self.gone_hidden(agent)
        }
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
        assert!(text.contains("2 sessions use this name"), "{text}");
        assert!(text.contains("(worker) | idle"), "{text}");
        let detail = super::super::layout_tests::agent_detail(&mut m);
        assert!(
            detail.contains("live | 2 streams | 0 unread | 2 sessions use this name"),
            "{detail}"
        );
        m.key(crossterm::event::KeyCode::Char('g')).unwrap();
        let text = screen(&m);
        assert!(text.contains("Fleet (4) | g hides gone"), "{text}");
        assert!(text.contains("(worker) | gone"), "{text}");
    }

    /// The web console tests the same cases (worker/test/web_console_live.test.mjs): one rule for both.
    #[test]
    fn every_filter_combination_agrees_with_the_shared_cases() {
        let shared: serde_json::Value =
            serde_json::from_str(include_str!("../../../schema/fleet-list-cases.json")).unwrap();
        let ids = |list: Vec<String>| {
            let mut list: Vec<String> = list
                .into_iter()
                .filter(|id| {
                    shared["agents"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|a| a["agent_id"] == *id)
                })
                .collect();
            list.sort();
            list
        };
        let cases = shared["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 16);
        for case in cases {
            let mut m = Model::new("example/repo");
            m.snapshot(
                serde_json::json!({"agents":shared["agents"],"leases":shared["leases"],
                "broker_time":shared["broker_time"],"last_seq":0,"messages":[]}),
            )
            .unwrap();
            m.show_retired = case["retired"] == true;
            m.show_gone = case["gone"] == true;
            m.show_services = case["services"] == true;
            m.role = super::super::model::ROLES
                .iter()
                .position(|role| case["role"] == *role)
                .unwrap();
            let fleet = m
                .agents()
                .iter()
                .map(|a| a["agent_id"].as_str().unwrap().to_owned())
                .collect();
            let to = m.targets().into_iter().map(|(id, _)| id).collect();
            let want =
                |key: &str| -> Vec<String> { serde_json::from_value(case[key].clone()).unwrap() };
            assert_eq!(ids(fleet), want("fleet"), "fleet of {case}");
            assert_eq!(ids(to), want("to"), "To of {case}");
            assert_eq!(
                m.gone_count() as u64,
                case["gone_count"].as_u64().unwrap(),
                "{case}"
            );
        }
    }
}
