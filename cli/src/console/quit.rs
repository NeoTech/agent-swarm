//! Quit keys of the console and the draft that a quit must keep (NeoTech/agent-swarm#313); Crossterm key events and docs/console.md.
use super::{
    ended::Draft,
    keys::{self, Action},
    model::{Mode, Model},
};
use crate::{error::CoorError, message, send::SendOptions};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// What the event loop does after one key.
pub(super) enum Flow {
    Continue(Option<SendOptions>),
    /// Leave the console. The text goes to the terminal after the restore.
    Quit(Option<String>),
}

/// Keeps a draft. The text says where it is; `None` means there was no draft.
pub(super) type Keep<'a> = &'a dyn Fn(&Draft) -> Result<Option<String>, CoorError>;

/// `q` in the view asks before it leaves an unsent draft. Ctrl-C does not ask.
/// Both keep the draft first.
pub(super) fn on_key(model: &mut Model, key: KeyEvent, keep: Keep) -> Result<Flow, CoorError> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        let sending = model.mode == Mode::Sending;
        return match keep(&model.draft()) {
            Ok(note) if sending => Ok(Flow::Quit(Some(format!(
                "A send was in progress: check the message log before you send it again. {}",
                note.unwrap_or_default()
            )))),
            Ok(note) => Ok(Flow::Quit(note)),
            // The send in progress holds the outbox and has its pending entry there.
            Err(err) if sending => Err(CoorError::Io(format!(
                "a send was in progress and the draft could not be kept: {err}. Check the message log before you send it again"
            ))),
            Err(err) => Err(CoorError::Io(format!(
                "the unsent draft could not be kept: {err}"
            ))),
        };
    }
    if keys::action(model, key.code) == Some(Action::Quit) {
        if model.mode == Mode::Browse {
            if model.body.trim().is_empty() {
                return Ok(Flow::Quit(None));
            }
            model.mode = Mode::Quit;
            model.ask(question(&model.target));
            return Ok(Flow::Continue(None));
        }
        if model.mode == Mode::Quit {
            return Ok(match keep(&model.draft()) {
                Ok(note) => Flow::Quit(note),
                // The console stays open, so the text is not lost.
                Err(err) => {
                    model.mode = Mode::Browse;
                    model.warn(format!(
                        "The draft could not be kept: {err}. Ctrl-C quits without it."
                    ));
                    Flow::Continue(None)
                }
            });
        }
    }
    Ok(Flow::Continue(model.key(key.code)?))
}

fn question(target: &str) -> String {
    // The To field is free text: a pasted token must not reach the status line.
    let to = if target.is_empty() || message::contains_token(target) {
        String::new()
    } else {
        format!(" to {target}")
    };
    format!("Unsent draft{to}. q again quits and keeps it in the outbox; Esc returns.")
}

impl Model {
    pub(super) fn draft(&self) -> Draft {
        Draft {
            target: self.target.clone(),
            body: self.body.clone(),
            nonce: self.nonce.clone(),
        }
    }
}

#[cfg(test)]
#[path = "quit_tests.rs"]
mod tests;
