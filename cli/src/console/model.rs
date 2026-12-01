//! Console state and input rules using Crossterm key events; docs/console.md and Ratatui documentation.
use crate::{error::CoorError, message, send::SendOptions};
use crossterm::event::KeyCode;
use serde_json::Value;
use std::collections::VecDeque;

#[derive(PartialEq, Eq)]
pub(super) enum Mode {
    Browse,
    Search,
    Target,
    Compose,
    Confirm,
    Sending,
}
pub(super) struct Model {
    pub channel: String,
    pub data: Value,
    pub messages: VecDeque<Value>,
    pub selected: usize,
    pub filter_agent: bool,
    pub show_services: bool,
    pub kind: usize,
    pub panel: usize,
    pub search: String,
    pub target: String,
    pub body: String,
    pub status: String,
    pub mode: Mode,
    pub scroll: u16,
    nonce: Option<String>,
}
impl Model {
    pub fn new(channel: &str) -> Self {
        Self {
            channel: channel.into(),
            data: Value::Null,
            messages: VecDeque::new(),
            selected: 0,
            filter_agent: false,
            show_services: false,
            kind: 0,
            panel: 0,
            search: String::new(),
            target: String::new(),
            body: String::new(),
            status: "Connecting".into(),
            mode: Mode::Browse,
            scroll: 0,
            nonce: None,
        }
    }
    pub fn agents(&self) -> Vec<&Value> {
        self.data["agents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|agent| {
                self.show_services || !matches!(agent["role"].as_str(), Some("reader" | "admin"))
            })
            .collect()
    }
    pub fn agent(&self) -> &str {
        self.agents()
            .get(self.selected)
            .and_then(|a| a["agent_id"].as_str())
            .unwrap_or("")
    }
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
    pub fn snapshot(&mut self, data: Value) -> Result<(), CoorError> {
        let invalid = || CoorError::Protocol("invalid console snapshot".into());
        let messages = data["messages"].as_array().ok_or_else(invalid)?;
        let channel = crate::channel::Channel::parse(&self.channel).map_err(|_| invalid())?;
        if !data["agents"].is_array() || !data["last_seq"].is_u64() {
            return Err(invalid());
        }
        let selected = self.agent().to_owned();
        for value in messages {
            let envelope = message::parse_envelope(value, &channel).map_err(|_| invalid())?;
            if self
                .messages
                .back()
                .and_then(message::seq_of)
                .is_none_or(|last| envelope.seq > last)
            {
                self.messages.push_back(value.clone());
            }
        }
        while self.messages.len() > 1000 {
            self.messages.pop_front();
        }
        self.status = if data["gap"].is_null() {
            "Feed current. Session ends after 15 min; sign in again to refresh.".into()
        } else {
            format!(
                "Retention gap: {}. Older messages have expired.",
                data["gap"]
            )
        };
        self.data = data;
        self.selected = self
            .agents()
            .iter()
            .position(|a| a["agent_id"].as_str() == Some(&selected))
            .unwrap_or(self.selected)
            .min(self.agents().len().saturating_sub(1));
        Ok(())
    }
    pub fn visible(&self) -> Vec<&Value> {
        let kinds = ["", "msg", "lease", "event"];
        self.messages
            .iter()
            .filter(|m| {
                (!self.filter_agent
                    || m["from"] == self.agent()
                    || m["to"] == self.agent()
                    || m["lease"]["holder"] == self.agent()
                    || m["body"]
                        .as_str()
                        .is_some_and(|body| body.contains(self.agent())))
                    && (self.kind == 0 || m["kind"] == kinds[self.kind])
                    && (self.search.is_empty()
                        || m.to_string()
                            .to_lowercase()
                            .contains(&self.search.to_lowercase()))
            })
            .collect()
    }
    fn send(&mut self) -> Result<Option<SendOptions>, CoorError> {
        let mut options = SendOptions::new(&self.target, &self.body);
        if let Err(err) = crate::send::check(&options) {
            self.status = err.to_string();
            return Ok(None);
        }
        if self.nonce.is_none() {
            self.nonce = Some(message::new_nonce().map_err(CoorError::Io)?);
        }
        options.nonce = self.nonce.clone();
        self.mode = Mode::Sending;
        self.status = "Sending; the broker must confirm storage.".into();
        Ok(Some(options))
    }
    pub fn sent(&mut self, result: Result<(), CoorError>) {
        match result {
            Ok(()) => {
                self.body.clear();
                self.nonce = None;
                self.mode = Mode::Browse;
                self.status = "Message stored.".into();
            }
            Err(err) => {
                self.mode = Mode::Compose;
                self.status = format!("{err}. Enter retries the same message and key.");
            }
        }
    }
    pub fn key(&mut self, key: KeyCode) -> Result<Option<SendOptions>, CoorError> {
        match self.mode {
            Mode::Confirm => {
                if key == KeyCode::Char('y') {
                    return self.send();
                }
                self.mode = Mode::Compose;
                self.status = "Broadcast canceled.".into();
            }
            Mode::Sending => {}
            Mode::Search => match key {
                KeyCode::Esc | KeyCode::Enter => self.mode = Mode::Browse,
                KeyCode::Backspace => {
                    self.search.pop();
                }
                KeyCode::Char(ch) if !ch.is_control() && self.search.len() < 256 => {
                    self.search.push(ch)
                }
                _ => {}
            },
            Mode::Target | Mode::Compose => {
                match key {
                    KeyCode::Esc => {
                        self.mode = Mode::Browse;
                        self.status = "Draft kept. Press m to edit.".into();
                    }
                    KeyCode::Tab => {
                        self.mode = if self.mode == Mode::Target {
                            Mode::Compose
                        } else {
                            Mode::Target
                        }
                    }
                    KeyCode::Enter => {
                        if self.mode == Mode::Target {
                            self.mode = Mode::Compose;
                        } else if self.target == "all" {
                            self.mode = Mode::Confirm;
                            self.status = "Send to the whole fleet? Press y to confirm; any other key cancels.".into();
                        } else {
                            return self.send();
                        }
                    }
                    KeyCode::Backspace if self.nonce.is_none() => {
                        if self.mode == Mode::Target {
                            self.target.pop();
                        } else {
                            self.body.pop();
                        }
                    }
                    KeyCode::Char(ch) if !ch.is_control() && self.nonce.is_none() => {
                        let text = if self.mode == Mode::Target {
                            &mut self.target
                        } else {
                            &mut self.body
                        };
                        if text.len() + ch.len_utf8() <= message::MAX_BODY_BYTES {
                            text.push(ch);
                        }
                    }
                    _ => {}
                }
            }
            Mode::Browse => match key {
                KeyCode::Char('s') => {
                    self.show_services = !self.show_services;
                    self.selected = 0;
                }
                KeyCode::Char('v') => {
                    self.panel = (self.panel + 1) % 4;
                    self.scroll = 0;
                }
                KeyCode::Up => self.selected = self.selected.saturating_sub(1),
                KeyCode::Down => {
                    self.selected = (self.selected + 1).min(self.agents().len().saturating_sub(1))
                }
                KeyCode::Char(' ') => {
                    self.filter_agent = !self.filter_agent;
                    self.scroll = 0;
                }
                KeyCode::Char('f') => {
                    self.kind = (self.kind + 1) % 4;
                    self.scroll = 0;
                }
                KeyCode::Char('/') => {
                    self.mode = Mode::Search;
                    self.search.clear();
                }
                KeyCode::PageUp => self.scroll = self.scroll.saturating_add(10),
                KeyCode::PageDown => self.scroll = self.scroll.saturating_sub(10),
                KeyCode::Char('m') | KeyCode::Char('b') if self.nonce.is_none() => {
                    if self.body.is_empty() {
                        self.target = if key == KeyCode::Char('b') {
                            "all".into()
                        } else {
                            self.agent().into()
                        };
                    }
                    self.mode = Mode::Target;
                }
                KeyCode::Char('m') => self.mode = Mode::Compose,
                _ => {}
            },
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn services_are_hidden_until_enabled_and_aliases_keep_agent_ids() {
        let mut m = Model::new("example/repo");
        m.snapshot(serde_json::json!({"agents":[
            {"agent_id":"reader","role":"reader"}, {"agent_id":"gh-123.session","role":"worker"},
            {"agent_id":"admin","role":"admin"}, {"agent_id":"owner","role":"channel-admin"}
        ],"aliases":[{"agent_id":"gh-123","name":"Pilot"}],"last_seq":0,"messages":[]}))
            .unwrap();
        assert_eq!(m.agents().len(), 2);
        assert_eq!(m.agent(), "gh-123.session");
        assert_eq!(m.display(m.agent()), "Pilot (session)");
        m.key(KeyCode::Char('s')).unwrap();
        assert_eq!(m.agents().len(), 4);
        m.key(KeyCode::Char('s')).unwrap();
        assert_eq!(m.agents().len(), 2);
    }
    #[test]
    fn broadcast_needs_confirmation_and_retry_keeps_nonce_and_body() {
        let mut m = Model::new("example/repo");
        m.target = "all".into();
        m.body = "check status".into();
        m.mode = Mode::Compose;
        assert!(m.key(KeyCode::Enter).unwrap().is_none());
        assert!(m.mode == Mode::Confirm);
        assert!(m.key(KeyCode::Char('n')).unwrap().is_none());
        m.key(KeyCode::Enter).unwrap();
        let sent = m.key(KeyCode::Char('y')).unwrap().unwrap();
        m.sent(Err(CoorError::Transport("test outage".into())));
        m.key(KeyCode::Char('x')).unwrap();
        assert_eq!(m.body, "check status");
        m.key(KeyCode::Enter).unwrap();
        let retried = m.key(KeyCode::Char('y')).unwrap().unwrap();
        assert_eq!(sent.nonce, retried.nonce);
    }
    #[test]
    fn rejects_invalid_snapshots_and_filters_by_selected_agent_and_search() {
        let mut m = Model::new("example/repo");
        assert!(m.snapshot(serde_json::json!({"messages":[]})).is_err());
        m.snapshot(serde_json::json!({"agents":[{"agent_id":"one"}],"last_seq":2,"messages":[
            {"v":1,"seq":1,"channel":"example/repo","kind":"msg","ts":"time","from":"one","to":"all","body":"hello"},
            {"v":1,"seq":2,"channel":"example/repo","kind":"msg","ts":"time","from":"two","to":"all","body":"other"}
        ]})).unwrap();
        m.filter_agent = true;
        assert_eq!(m.visible().len(), 1);
        m.search = "absent".into();
        assert!(m.visible().is_empty());
    }
}
