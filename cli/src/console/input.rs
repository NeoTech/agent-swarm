//! Compose, send and key input rules of the console, using Crossterm key events; docs/console.md and Ratatui documentation.
use super::model::{Mode, Model, ROLES};
use crate::{error::CoorError, message, send::SendOptions};
use crossterm::event::KeyCode;

impl Model {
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
        self.ask("Sending; the broker must confirm storage.".into());
        Ok(Some(options))
    }
    pub fn sent(&mut self, result: Result<(), CoorError>) {
        match result {
            Ok(()) => {
                self.body.clear();
                self.nonce = None;
                self.mode = Mode::Browse;
                self.say(format!("Sent to {}. Message stored.", self.target));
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
                self.say("Broadcast canceled.".into());
            }
            Mode::Sending => {}
            // The second `q` is in quit.rs.
            Mode::Quit => {
                if key == KeyCode::Esc {
                    self.mode = Mode::Browse;
                    self.say("Draft kept. Press m to edit.".into());
                }
            }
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
                        self.say("Draft kept. Press m to edit.".into());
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
                            self.ask("Send to the whole fleet? Press y to confirm; any other key cancels.".into());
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
