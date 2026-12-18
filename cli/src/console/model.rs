//! Console state, snapshot and filter rules; docs/console.md. Input rules are in input.rs.
use crate::{error::CoorError, message};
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
    /// The text of the fleet filter takes the keys.
    Filter,
    Target,
    Compose,
    Confirm,
    Sending,
    /// `q` with an unsent draft waits for a second `q` or Esc.
    Quit,
    /// The send modal shows that the message is stored, until this time or a key.
    Sent(std::time::Instant),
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
    /// `o`: the fleet shows only agents with an old client (#314).
    pub outdated: bool,
    /// The fleet order of `S`, an index of fleet_order::SORTS.
    pub sort: usize,
    /// `t`: the first message of the only thread that the list shows.
    pub thread: Option<u64>,
    pub bell: super::bell::Bell,
    /// The search of the view pane.
    pub search: String,
    /// The filter of the fleet list; the view search does not change the fleet.
    pub fleet_filter: String,
    pub target: String,
    pub body: String,
    pub status: super::status_line::Status,
    pub mode: Mode,
    pub cursor: super::cursor::Cursor,
    pub role: usize,
    pub help: bool,
    pub help_scroll: super::help::Scroll,
    pub expanded: bool,
    /// The detail of the selected agent is open (#310).
    pub profile: bool,
    /// `x`: the message detail shows the raw JSON (#312).
    pub raw: bool,
    pub detail_scroll: super::help::Scroll,
    /// The text that the screen shows for a copy by hand.
    pub copy_text: Option<String>,
    /// The last text that went to the clipboard: a second `y` shows it.
    pub copied: Option<String>,
    /// The OSC 52 sequence that the event loop writes after the draw.
    pub clipboard: Option<String>,
    /// True when the terminal can take OSC 52 and OSC 8.
    pub terminal_copies: bool,
    /// The URL parts of the last draw.
    pub links: std::cell::RefCell<Vec<super::term::Spot>>,
    /// The layout, the hidden sections and the zoom that the user chose (#321).
    pub arrange: super::arrange::Arrange,
    /// The layout of the last draw (#310).
    pub size: std::cell::Cell<super::layout::Class>,
    pub health: Value,
    pub can_send: bool,
    /// The search text of the To field.
    pub query: String,
    /// Why the send modal did not send.
    pub refusal: Option<String>,
    pub template: usize,
    pub nonce: Option<String>,
    pub audit: super::audit::Audit,
    pub doing: super::doing::Doing,
    /// The agent id of this console session; empty when the broker did not say.
    pub me: String,
    pub me_unknown: bool,
    /// False when NO_COLOR or a terminal without colour asks for plain text.
    pub colour: bool,
    /// A send to a state filter of the To field (#508).
    pub group: super::group::Group,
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
            outdated: false,
            sort: 0,
            thread: None,
            bell: Default::default(),
            search: String::new(),
            fleet_filter: String::new(),
            target: String::new(),
            body: String::new(),
            status: super::status_line::Status::connecting(),
            mode: Mode::Browse,
            cursor: Default::default(),
            role: 0,
            help: false,
            help_scroll: super::help::Scroll::default(),
            expanded: false,
            profile: false,
            raw: false,
            detail_scroll: super::help::Scroll::default(),
            copy_text: None,
            copied: None,
            clipboard: None,
            terminal_copies: false,
            links: Default::default(),
            arrange: Default::default(),
            size: Default::default(),
            health: Value::Null,
            can_send: true,
            query: String::new(),
            refusal: None,
            template: 0,
            nonce: None,
            audit: super::audit::Audit::default(),
            doing: super::doing::Doing::default(),
            me: String::new(),
            me_unknown: false,
            colour: true,
            group: Default::default(),
        }
    }
    pub fn agents(&self) -> Vec<&Value> {
        let mut agents = self.unfiltered_agents();
        agents.retain(|agent| self.fleet_matches(agent));
        self.sort_agents(&mut agents);
        agents
    }
    /// The fleet before the text filter; the fleet title counts it.
    pub fn unfiltered_agents(&self) -> Vec<&Value> {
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
                }) && self.doing_shown(agent)
                    && self.version_shown(agent)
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
            self.feed_current();
        } else {
            self.feed_warn(format!(
                "Retention gap: {}. Older messages have expired.",
                data["gap"]
            ));
        }
        self.can_send = data["can_send"].as_bool().unwrap_or(true)
            && !matches!(data["role"].as_str(), Some("viewer" | "reader"));
        self.data = data;
        self.note_stalled();
        self.drop_old_thread();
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
        let shown = self
            .in_threads()
            .into_iter()
            .filter(|m| {
                (!self.filter_agent
                    || m["from"] == agent
                    || m["to"] == agent
                    || m["lease"]["holder"] == agent
                    || m["body"].as_str().is_some_and(|body| body.contains(agent)))
                    && (self.kind == 0 || m["kind"] == kinds[self.kind])
                    && (self.role == 0
                        || self.data["agents"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .any(|a| a["agent_id"] == m["from"] && a["role"] == ROLES[self.role]))
            })
            .collect();
        self.thread_order(shown)
    }
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
