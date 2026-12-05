//! The actions on the selected message: answer the sender and copy (NeoTech/agent-swarm#312); docs/console.md.
use super::{
    detail_text, help,
    model::{Mode, Model},
    term,
    view::safe,
};
use crate::{message, send::SendOptions};
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
    widgets::{Clear, Paragraph},
    Frame,
};

/// The broker writes events under this id; it reads no inbox.
const BROKER: &str = "broker";

impl Model {
    /// `a`: open the send box to the exact sender. The type-to-search of the To field does not
    /// run, so a sender id that is a part of another id stays.
    pub(super) fn reply(&mut self) {
        if !self.can_send {
            return self.warn("Viewer access: sending is disabled.".into());
        }
        let Some(from) = self
            .selected_message()
            .and_then(|message| message["from"].as_str())
            .map(str::to_owned)
        else {
            return self.warn("No message selected.".into());
        };
        if from == BROKER || crate::send::check(&SendOptions::new(&from, "answer")).is_err() {
            return self.warn("This sender takes no answer.".into());
        }
        // A draft never gets a new recipient without the person.
        if !self.body.is_empty() && self.target != from {
            // The To field is free text: a pasted token must not reach the status line.
            let to = if message::contains_token(&self.target) {
                "another recipient".to_owned()
            } else {
                safe(&self.target)
            };
            return self.warn(format!(
                "A draft to {to} is open. Press m and send or erase it first."
            ));
        }
        if self.nonce.is_none() {
            self.refusal = None;
        }
        self.target = from;
        self.query.clear();
        self.mode = Mode::Compose;
    }

    /// `y`: copy the URL of the selected message, or its body when it has none. A second `y`, or
    /// a terminal that cannot copy, shows the text.
    pub(super) fn copy(&mut self) {
        let Some(message) = self.selected_message() else {
            return self.warn("No message selected.".into());
        };
        let (what, text) = match self.message_urls(message).into_iter().next() {
            Some(url) => ("URL", url),
            None => {
                let body = message["body"].as_str().unwrap_or("");
                let lines: Vec<String> = detail_text::body_lines(body).collect();
                // No line break at the end: a paste into a shell must not run by itself.
                ("body", lines.join("\n").trim_end().to_owned())
            }
        };
        if !self.terminal_copies || self.copied.as_ref() == Some(&text) {
            self.copied = None;
            self.detail_scroll.top = 0;
            self.copy_text = Some(text);
            return;
        }
        self.clipboard = Some(term::copy(&text));
        self.copied = Some(text);
        self.say(format!(
            "Copy of the {what} sent to the terminal. Not in the clipboard? y shows the text."
        ));
    }
}

/// The text to copy by hand, with no border at its sides.
pub(super) fn draw_copy(frame: &mut Frame, model: &Model, area: Rect) {
    let Some(text) = &model.copy_text else {
        return;
    };
    let width = usize::from(area.width).max(1);
    let rows: Vec<Line> = text
        .split('\n')
        .flat_map(|line| help::wrap(line, width))
        .map(Line::from)
        .collect();
    let height = usize::from(area.height.saturating_sub(1));
    let top = model.detail_scroll.fit(rows.len(), height);
    let title = Line::styled(
        "Select the text to copy it | Esc closes",
        Style::default().add_modifier(Modifier::BOLD),
    );
    let lines: Vec<Line> = std::iter::once(title)
        .chain(rows.into_iter().skip(top).take(height))
        .collect();
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines), area);
}
