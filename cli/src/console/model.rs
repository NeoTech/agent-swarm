//! Console state and input rules using Crossterm key events; docs/console.md and Ratatui documentation.
use crate::{error::CoorError, message, send::SendOptions};
use crossterm::event::KeyCode;
use serde_json::Value;
use std::collections::VecDeque;

pub(super) const ROLES: [&str; 8] = [
    "all",
    "worker",
    "reader",
    "admin",
    "console",
    "sender",
    "coordinator",
    "channel-admin",
];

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
    pub agent_filter: String,
    pub show_services: bool,
    pub show_retired: bool,
    pub show_gone: bool,
    pub kind: usize,
    pub panel: usize,
    pub search: String,
    pub target: String,
    pub body: String,
    pub status: String,
    pub mode: Mode,
    pub scroll: u16,
    pub role: usize,
    pub help: bool,
    pub expanded: bool,
    pub health: Value,
    pub can_send: bool,
    pub target_index: usize,
    pub template: usize,
    pub nonce: Option<String>,
    pub audit: super::audit::Audit,
    pub doing: super::doing::Doing,
    /// The agent id of this console session; empty when the broker did not say.
    pub me: String,
    pub me_unknown: bool,
    /// False when NO_COLOR or a terminal without colour asks for plain text.
    pub colour: bool,
    /// The last status line that reports an error or a refusal.
    pub alert: String,
}
impl Model {
    pub fn new(channel: &str) -> Self {
        Self {
            channel: channel.into(),
            data: Value::Null,
            messages: VecDeque::new(),
            selected: 0,
            filter_agent: false,
            agent_filter: String::new(),
            show_services: false,
            show_retired: false,
            show_gone: false,
            kind: 0,
            panel: 0,
            search: String::new(),
            target: String::new(),
            body: String::new(),
            status: "Connecting".into(),
            mode: Mode::Browse,
            scroll: 0,
            role: 0,
            help: false,
            expanded: false,
            health: Value::Null,
            can_send: true,
            target_index: 0,
            template: 0,
            nonce: None,
            audit: super::audit::Audit::default(),
            doing: super::doing::Doing::default(),
            me: String::new(),
            me_unknown: false,
            colour: true,
            alert: String::new(),
        }
    }
    pub fn agents(&self) -> Vec<&Value> {
        self.data["agents"]
            .as_array()
            .into_iter()
            .flatten()
            // Issues #150 and #238: retired and gone agents are hidden until R or g shows them.
            .filter(|agent| self.listed(agent))
            .filter(|agent| {
                (if self.role == 0 {
                    self.show_services
                        || !matches!(agent["role"].as_str(), Some("reader" | "admin"))
                } else {
                    agent["role"] == ROLES[self.role]
                }) && self.matches(agent)
                    && self.doing_shown(agent)
            })
            .collect()
    }
    pub fn agent(&self) -> &str {
        self.agents()
            .get(self.selected)
            .and_then(|a| a["agent_id"].as_str())
            .unwrap_or("")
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
        if data["gap"].is_null() {
            self.status =
                "Feed current. The session ends on revoke, lost permission or 30 idle days.".into();
        } else {
            self.warn(format!(
                "Retention gap: {}. Older messages have expired.",
                data["gap"]
            ));
        }
        self.can_send = data["can_send"].as_bool().unwrap_or(true)
            && !matches!(data["role"].as_str(), Some("viewer" | "reader"));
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
        let agent = if self.agent_filter.is_empty() {
            self.agent()
        } else {
            &self.agent_filter
        };
        self.messages
            .iter()
            .filter(|m| {
                (!self.filter_agent
                    || m["from"] == agent
                    || m["to"] == agent
                    || m["lease"]["holder"] == agent
                    || m["body"].as_str().is_some_and(|body| body.contains(agent)))
                    && (self.kind == 0 || m["kind"] == kinds[self.kind])
                    && self.matches(m)
                    && (self.role == 0
                        || self.data["agents"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .any(|a| a["agent_id"] == m["from"] && a["role"] == ROLES[self.role]))
            })
            .collect()
    }
    fn send(&mut self) -> Result<Option<SendOptions>, CoorError> {
        if !self.can_send {
            self.warn("Viewer access: sending is disabled.".into());
            return Ok(None);
        }
        if super::extras::has_placeholders(&self.body) {
            self.warn("Fill each <placeholder> before sending.".into());
            return Ok(None);
        }
        let mut options = SendOptions::new(&self.target, &self.body);
        if let Err(err) = crate::send::check(&options) {
            self.warn(err.to_string());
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
                self.status = format!("Sent to {}. Message stored.", self.target);
            }
            Err(err) => {
                self.mode = Mode::Compose;
                self.warn(format!("{err}. Enter retries the same message and key."));
            }
        }
    }
    pub fn key(&mut self, key: KeyCode) -> Result<Option<SendOptions>, CoorError> {
        if self.mode == Mode::Browse && (self.audit_key(key) || self.doing_key(key)) {
            return Ok(None);
        }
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
                KeyCode::Char(ch)
                    if !ch.is_control() && self.search.len() + ch.len_utf8() <= 256 =>
                {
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
                    KeyCode::Up | KeyCode::Down
                        if self.mode == Mode::Target && self.nonce.is_none() =>
                    {
                        let targets = self.targets();
                        self.target_index = if key == KeyCode::Down {
                            (self.target_index + 1) % targets.len()
                        } else {
                            (self.target_index + targets.len() - 1) % targets.len()
                        };
                        self.target = targets[self.target_index].0.clone();
                    }
                    KeyCode::F(2) if self.nonce.is_none() => {
                        self.body = super::extras::TEMPLATES[self.template].into();
                        self.template = (self.template + 1) % super::extras::TEMPLATES.len();
                        self.mode = Mode::Compose;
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
                KeyCode::Char('?') => self.help = !self.help,
                KeyCode::Esc => {
                    self.help = false;
                    self.expanded = false;
                }
                KeyCode::Enter => self.expanded = !self.expanded,
                KeyCode::F(2) if self.can_send && self.nonce.is_none() => {
                    self.body = super::extras::TEMPLATES[self.template].into();
                    self.template = (self.template + 1) % super::extras::TEMPLATES.len();
                    self.mode = Mode::Compose;
                }
                KeyCode::Char('r') => {
                    self.role = (self.role + 1) % ROLES.len();
                    self.selected = 0;
                }
                KeyCode::Char('c') => {
                    self.search.clear();
                    self.filter_agent = false;
                    self.role = 0;
                    self.kind = 0;
                    self.doing.filter = 0;
                    self.scroll = 0;
                }
                KeyCode::Char('s') => {
                    self.show_services = !self.show_services;
                    self.selected = 0;
                }
                KeyCode::Char('R') => {
                    self.show_retired = !self.show_retired;
                    self.selected = 0;
                }
                KeyCode::Char('g') => {
                    self.show_gone = !self.show_gone;
                    self.selected = 0;
                }
                KeyCode::Char('v') => {
                    self.panel = (self.panel + 1) % (super::audit::PANEL + 1);
                    self.scroll = 0;
                }
                KeyCode::Up => self.selected = self.selected.saturating_sub(1),
                KeyCode::Down => {
                    self.selected = (self.selected + 1).min(self.agents().len().saturating_sub(1))
                }
                KeyCode::Char(' ') if !self.agent().is_empty() => {
                    self.filter_agent = !self.filter_agent;
                    self.agent_filter = self.agent().to_owned();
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
                KeyCode::PageUp => self.scroll = self.scroll.saturating_add(1),
                KeyCode::PageDown => self.scroll = self.scroll.saturating_sub(1),
                KeyCode::Char('m') | KeyCode::Char('b') if !self.can_send => {
                    self.warn("Viewer access: sending is disabled.".into());
                }
                KeyCode::Char('m') | KeyCode::Char('b') if self.nonce.is_none() => {
                    if self.body.is_empty() {
                        self.target = if key == KeyCode::Char('b') {
                            "all".into()
                        } else {
                            self.agent().into()
                        };
                    }
                    self.target_index = self
                        .targets()
                        .iter()
                        .position(|(id, _)| id == &self.target)
                        .unwrap_or(0);
                    self.mode = Mode::Target;
                }
                KeyCode::Char('m') => self.mode = Mode::Compose,
                _ => {}
            },
        }
        self.selected = self.selected.min(self.agents().len().saturating_sub(1));
        Ok(None)
    }
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
