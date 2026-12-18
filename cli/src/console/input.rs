//! Compose, send and key input rules of the console, using Crossterm key events; docs/console.md and Ratatui documentation.
//! The keys are in keys.rs. This file does the action of a key.
use super::{
    arrange::Section,
    cursor::Focus,
    find,
    keys::{self, Action},
    layout::Class,
    model::{Mode, Model, ROLES},
};
use crate::{error::CoorError, message, send::SendOptions};
use crossterm::event::KeyCode;
use std::time::{Duration, Instant};

/// The send modal shows a stored message for this long.
pub(super) const SENT_TIME: Duration = Duration::from_secs(2);

impl Model {
    /// The reason shows on the status line and in the send modal.
    fn refuse(&mut self, reason: String) {
        self.refusal = Some(reason.clone());
        self.warn(reason);
    }
    fn send(&mut self) -> Result<Option<SendOptions>, CoorError> {
        // A broadcast question that ends here goes back to the body.
        self.mode = Mode::Compose;
        if !self.can_send {
            self.refuse("Viewer access: sending is disabled.".into());
            return Ok(None);
        }
        if super::extras::has_placeholders(&self.body) {
            self.refuse("Fill each <placeholder> before sending.".into());
            return Ok(None);
        }
        let mut options = SendOptions::new(&self.target, &self.body);
        if let Err(err) = crate::send::check(&options) {
            self.refuse(err.to_string());
            return Ok(None);
        }
        if self.nonce.is_none() {
            self.nonce = Some(message::new_nonce().map_err(CoorError::Io)?);
        }
        options.nonce = self.nonce.clone();
        self.mode = Mode::Sending;
        self.refusal = None;
        self.ask("Sending; the broker must confirm storage.".into());
        Ok(Some(options))
    }
    pub fn sent(&mut self, result: Result<(), CoorError>) -> Option<SendOptions> {
        if self.in_group() {
            return self.group_sent(result); // #508: the next message of the group
        }
        self.group.note = None;
        match result {
            Ok(()) => {
                self.body.clear();
                self.nonce = None;
                self.refusal = None;
                self.mode = Mode::Sent(Instant::now() + SENT_TIME);
                self.say(format!("Sent to {}. Message stored.", self.target));
            }
            Err(err) => {
                self.mode = Mode::Compose;
                // No key name here: the key line of the modal has the keys of its field.
                self.refuse(format!(
                    "{err}. A new send retries the same message and key."
                ));
            }
        }
        None
    }
    pub fn key(&mut self, key: KeyCode) -> Result<Option<SendOptions>, CoorError> {
        // Issue #310: no key acts on what is not on the screen. `q` and Ctrl-C are in quit.rs.
        if self.size.get() == Class::TooSmall {
            return Ok(None);
        }
        let action = keys::action(self, key);
        match self.mode {
            Mode::Confirm if self.in_group() => {
                return Ok(self.group_key(action == Some(Action::Confirm)))
            }
            Mode::Confirm => {
                if action == Some(Action::Confirm) {
                    return self.send();
                }
                self.mode = Mode::Compose;
                self.say("Broadcast canceled.".into());
            }
            Mode::Sending => {}
            Mode::Sent(_) => {
                if action == Some(Action::Close) {
                    self.mode = Mode::Browse;
                }
            }
            // The second `q` is in quit.rs.
            Mode::Quit => {
                if action == Some(Action::Cancel) {
                    self.keep_draft();
                }
            }
            Mode::Search => self.search_key(action, key),
            Mode::Filter => self.filter_key(action, key),
            Mode::Target | Mode::Compose => {
                if let Some(options) = self.compose_key(action, key)? {
                    return Ok(Some(options));
                }
            }
            Mode::Browse => {
                if let Some(action) = action {
                    self.browse(action, key);
                }
            }
        }
        self.selected = self.selected.min(self.agents().len().saturating_sub(1));
        Ok(None)
    }
    fn keep_draft(&mut self) {
        self.mode = Mode::Browse;
        self.say("Draft kept. Press m to edit.".into());
    }
    fn search_key(&mut self, action: Option<Action>, key: KeyCode) {
        match (action, key) {
            (Some(Action::SearchKeep), _) => self.mode = Mode::Browse,
            (Some(Action::SearchClear), _) => {
                self.search.clear();
                self.mode = Mode::Browse;
            }
            (Some(Action::Erase), _) => {
                self.search.pop();
            }
            (None, KeyCode::Char(ch)) => find::type_into(&mut self.search, ch),
            _ => {}
        }
    }
    fn filter_key(&mut self, action: Option<Action>, key: KeyCode) {
        match (action, key) {
            (Some(Action::FilterKeep), _) => self.close_filter(false),
            (Some(Action::FilterClear), _) => self.close_filter(true),
            (Some(Action::Erase), _) => self.keep_selected(|model| {
                model.fleet_filter.pop();
            }),
            (None, KeyCode::Char(ch)) => {
                self.keep_selected(|model| find::type_into(&mut model.fleet_filter, ch))
            }
            _ => {}
        }
    }
    /// A key in the To field or the body.
    fn compose_key(
        &mut self,
        action: Option<Action>,
        key: KeyCode,
    ) -> Result<Option<SendOptions>, CoorError> {
        // A send that failed keeps its text and its retry key (see keys::held for the keys).
        let open = self.nonce.is_none();
        match action {
            Some(Action::Cancel) => self.keep_draft(),
            Some(Action::Field) => {
                self.query.clear();
                self.mode = if self.mode == Mode::Target {
                    Mode::Compose
                } else {
                    Mode::Target
                }
            }
            Some(Action::Pick) => {
                self.refusal = None;
                self.pick_recipient(key == KeyCode::Down);
            }
            Some(Action::Template) => self.use_template(),
            Some(Action::Next) => {
                self.query.clear();
                self.mode = Mode::Compose;
            }
            Some(Action::Submit) => {
                if let Some(filter) = super::group::filter_of(&self.target) {
                    return Ok(self.start_group(filter));
                }
                if self.target != "all" {
                    return self.send();
                }
                self.mode = Mode::Confirm;
                self.ask(
                    "Send to the whole fleet? Press y to confirm; any other key cancels.".into(),
                );
            }
            Some(Action::Erase) => {
                self.refusal = None;
                if self.mode == Mode::Target {
                    self.erase_recipient();
                } else {
                    self.body.pop();
                }
            }
            None if open => {
                if let KeyCode::Char(ch) = key {
                    self.refusal = None;
                    if self.mode == Mode::Target {
                        self.type_recipient(ch);
                    } else {
                        self.type_body(ch);
                    }
                }
            }
            _ => {}
        }
        Ok(None)
    }
    /// Open the send modal. A draft keeps its recipient; a new message goes to the selected agent,
    /// or to `all`. With no recipient the cursor is in the To field.
    fn open_send(&mut self, broadcast: bool) {
        if self.nonce.is_none() {
            if self.body.is_empty() {
                self.target = if broadcast {
                    "all".into()
                } else {
                    self.agent().into()
                };
            }
            self.refusal = None;
        }
        self.query.clear();
        self.mode = if self.target.is_empty() {
            Mode::Target
        } else {
            Mode::Compose
        };
    }
    fn use_template(&mut self) {
        self.body = super::extras::TEMPLATES[self.template].into();
        self.template = (self.template + 1) % super::extras::TEMPLATES.len();
        self.query.clear();
        self.refusal = None;
        self.mode = Mode::Compose;
    }
    pub(super) fn show_view(&mut self, panel: usize) {
        // A view key shows the view: it opens a hidden view pane (#321), and with one pane on
        // the screen it takes the focus.
        self.arrange.hide_view = false;
        if self.size.get().one_pane() {
            self.cursor.focus = Focus::View;
        }
        // The view takes the place of an open agent detail.
        self.profile = false;
        if panel != self.panel {
            self.panel = panel;
            self.cursor.reset_line();
        }
    }
    /// True when a detail that Enter opened has the focus: the page keys scroll it.
    fn detail_open(&self) -> bool {
        self.profile || (self.expanded && self.panel == 0 && self.cursor.focus == Focus::View)
    }
    /// A key of the text to copy by hand.
    fn copy_key(&mut self, action: Action, key: KeyCode) {
        match action {
            Action::Close => self.copy_text = None,
            Action::HelpLine => self.detail_scroll.move_by(key == KeyCode::Down, false),
            Action::HelpPage => self.detail_scroll.move_by(key == KeyCode::PageDown, true),
            _ => {}
        }
    }
    /// A key of the view or of the help overlay.
    fn browse(&mut self, action: Action, key: KeyCode) {
        if self.copy_text.is_some() {
            return self.copy_key(action, key);
        }
        // A detail that shows all of its rows leaves the page keys to the cursor.
        if action == Action::Page && self.detail_open() && self.detail_scroll.scrolls() {
            return self.detail_scroll.move_by(key == KeyCode::PageDown, true);
        }
        // Another item or another form of the detail starts at its top.
        if matches!(
            action,
            Action::Move
                | Action::Page
                | Action::Edge
                | Action::Unread
                | Action::Thread
                | Action::Close
                | Action::Detail
                | Action::Profile
                | Action::Raw
                | Action::Focus
                | Action::View
                | Action::SelectView
        ) {
            self.detail_scroll.top = 0;
        }
        match action {
            Action::Help => {
                self.help = !self.help;
                self.help_scroll.top = 0;
            }
            Action::HelpLine => self.help_scroll.move_by(key == KeyCode::Down, false),
            Action::HelpPage => self.help_scroll.move_by(key == KeyCode::PageDown, true),
            // Esc closes the help; with no help it closes the agent or the message detail.
            Action::Close if self.help => self.help = false,
            Action::Close if self.profile => self.profile = false,
            Action::Close => self.close_detail(),
            Action::Detail if self.expanded => self.close_detail(),
            Action::Detail => self.open_detail(),
            Action::Reply => self.reply(),
            Action::Unread => self.next_unread(),
            Action::Thread => self.toggle_thread(),
            Action::Outdated => self.toggle_outdated(),
            Action::Sort => self.next_sort(),
            Action::Copy => self.copy(),
            Action::Raw => {
                self.raw = !self.raw;
                // The detail column of a wide terminal shows it without Enter.
                if !self.expanded && !self.size.get().detail_area() {
                    self.open_detail();
                }
            }
            Action::Template if self.can_send => {
                self.open_send(false);
                self.use_template();
            }
            Action::Role => {
                self.role = (self.role + 1) % ROLES.len();
                self.selected = 0;
            }
            Action::Doing => self.next_doing_filter(),
            Action::Operation | Action::Since | Action::Reload => self.audit_action(action),
            Action::Clear => {
                if self.panel == super::audit::PANEL {
                    self.audit.op = 0;
                    self.audit.since = 0;
                }
                self.search.clear();
                self.keep_selected(|model| {
                    model.fleet_filter.clear();
                    model.filter_agent = false;
                    model.role = 0;
                    model.doing.filter = 0;
                    model.outdated = false;
                });
                self.thread = None;
                self.kind = 0;
                self.cursor.reset_line();
            }
            Action::Services => {
                self.show_services = !self.show_services;
                self.selected = 0;
            }
            Action::Retired => {
                self.show_retired = !self.show_retired;
                self.selected = 0;
            }
            Action::Gone => {
                self.show_gone = !self.show_gone;
                self.selected = 0;
            }
            Action::View => self.show_view((self.panel + 1) % (super::audit::PANEL + 1)),
            Action::SelectView => {
                if let KeyCode::Char(number @ '1'..='5') = key {
                    self.show_view(number as usize - '1' as usize);
                }
            }
            Action::Profile => self.profile = !self.profile && !self.agent().is_empty(),
            Action::Focus => {
                self.profile = false;
                self.cursor.focus = self.other_focus();
            }
            Action::Layout => self.next_layout(),
            Action::Zoom => self.toggle_zoom(),
            Action::Hide => match key {
                KeyCode::Char('F') => self.toggle_section(Section::Fleet),
                KeyCode::Char('V') => self.toggle_section(Section::View),
                _ => self.toggle_section(Section::Detail),
            },
            Action::Move | Action::Page | Action::Edge => {
                self.move_cursor(key);
                // An open message must not change when a new one arrives (#312).
                if self.expanded && self.panel == 0 && self.cursor.focus == Focus::View {
                    self.open_detail();
                }
            }
            Action::AgentOnly if !self.agent().is_empty() => {
                self.filter_agent = !self.filter_agent;
                self.agent_filter = self.agent().to_owned();
                self.cursor.reset_line();
            }
            Action::Kind => {
                self.kind = (self.kind + 1) % 4;
            }
            Action::SearchOpen => self.mode = Mode::Search,
            Action::FilterOpen => {
                self.profile = false;
                self.mode = Mode::Filter;
            }
            Action::Message | Action::Broadcast if !self.can_send => {
                self.warn("Viewer access: sending is disabled.".into());
            }
            Action::Message | Action::Broadcast => self.open_send(action == Action::Broadcast),
            _ => {}
        }
    }
}
