//! Colours of the terminal console (issue #299): the named ANSI colours of the Ratatui `Color` public API, and the NO_COLOR convention (no-color.org).
//! Only named colours and no background: the terminal theme picks the shades, on dark and on light.
//! Colour is never the only sign: each styled item also has a marker or a word.
//! No blue, yellow or dark grey here: a default theme can make each hard to read or invisible.
use super::model::Model;
use crate::error::CoorError;
use ratatui::{
    buffer::Buffer,
    style::{Color, Modifier, Style},
};
use serde_json::Value;

/// False for a non-empty `NO_COLOR` and for `TERM=dumb`.
pub(super) fn enabled(env: &dyn Fn(&str) -> Option<String>) -> bool {
    env("NO_COLOR").is_none_or(|value| value.is_empty()) && env("TERM").as_deref() != Some("dumb")
}

/// Remove each colour from a drawn screen. Text and bold or italic stay.
pub(super) fn strip(buffer: &mut Buffer) {
    for cell in &mut buffer.content {
        cell.fg = Color::Reset;
        cell.bg = Color::Reset;
    }
}

/// The agent id of a `GET .../identity` answer.
pub(super) fn own_agent(answer: &Value) -> Option<String> {
    answer["agent"]
        .as_str()
        .filter(|id| crate::message::is_agent_id(id))
        .map(str::to_owned)
}

fn plain(colour: Color) -> Style {
    Style::default().fg(colour)
}

fn bold(colour: Color) -> Style {
    plain(colour).add_modifier(Modifier::BOLD)
}

/// Bold in the foreground of the terminal theme.
fn strong() -> Style {
    Style::default().add_modifier(Modifier::BOLD)
}

/// Dim in the foreground of the terminal theme.
fn faint() -> Style {
    Style::default().add_modifier(Modifier::DIM)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction {
    /// Sent by the agent id of this console.
    Sent,
    Received,
    /// Received, to the whole fleet.
    ToAll,
    /// A lease or queue notice of the broker; no person or agent wrote it.
    Notice,
}

impl Direction {
    pub(super) fn of(message: &Value, me: &str) -> Self {
        if matches!(message["kind"].as_str(), Some("lease" | "event")) {
            Self::Notice
        } else if !me.is_empty() && message["from"] == me {
            Self::Sent
        } else if message["to"] == "all" {
            Self::ToAll
        } else {
            Self::Received
        }
    }
    pub(super) fn marker(self) -> char {
        match self {
            Self::Sent => '→',
            Self::Received => '<',
            Self::ToAll => '*',
            Self::Notice => '-',
        }
    }
    pub(super) fn style(self) -> Style {
        match self {
            Self::Sent => bold(Color::Green),
            Self::Received => plain(Color::Cyan),
            Self::ToAll => bold(Color::Magenta),
            Self::Notice => faint(),
        }
    }
}

/// The style of a text message by its first word, in capitals.
fn word_style(body: &str) -> Style {
    let end = body
        .find(|c: char| !c.is_ascii_uppercase())
        .unwrap_or(body.len());
    let (word, rest) = body.split_at(end);
    // `GOOD` and `Please` are not order words: a space or a mark must end the word.
    if !rest
        .chars()
        .next()
        .is_none_or(|c| c.is_whitespace() || ":.,!;".contains(c))
    {
        return Style::default();
    }
    match word {
        "HOLD" | "STOP" | "FREEZE" | "ERROR" | "REFUSED" | "FAIL" | "BLOCKED" => bold(Color::Red),
        "GO" => bold(Color::Green),
        "ORDER" => bold(Color::Magenta),
        "ASK" => strong(),
        "REQ" => bold(Color::Cyan),
        // `ACK UPDATE refused: <reason>` is the refusal of docs/protocol.md.
        "ACK" if rest.starts_with(" UPDATE refused") => bold(Color::Red),
        "ACK" | "STATUS" | "RESULT" | "DONE" | "FYI" => strong(),
        _ => Style::default(),
    }
}

/// The style of the text of a message, by its kind.
pub(super) fn kind_style(message: &Value) -> Style {
    match message["kind"].as_str() {
        Some("lease") => match message["lease"]["op"]
            .as_str()
            .or_else(|| message["lease"]["action"].as_str())
        {
            Some("take" | "renew") => plain(Color::Green),
            Some("release" | "expire") => strong(),
            _ => Style::default(),
        },
        Some("event") => {
            let event = message["event"].as_str().unwrap_or("");
            if ["refus", "fail", "error"]
                .iter()
                .any(|word| event.contains(word))
            {
                bold(Color::Red)
            } else {
                plain(Color::Cyan)
            }
        }
        Some("command") => bold(Color::Magenta),
        Some("ack") => strong(),
        _ => word_style(message["body"].as_str().unwrap_or("")),
    }
}

/// The colour of the live state word of a Fleet row.
pub(super) fn state_style(state: &str) -> Style {
    match state {
        "live" => plain(Color::Green),
        "idle" => strong(),
        "gone" => faint(),
        _ => Style::default(),
    }
}

impl Model {
    /// Take the `GET .../identity` answer. A failure stays in the Messages title,
    /// because the next snapshot replaces the status line.
    pub(super) fn identify(&mut self, answer: Result<Value, CoorError>) {
        let id = answer.and_then(|answer| {
            own_agent(&answer).ok_or_else(|| CoorError::Protocol("invalid identity".into()))
        });
        self.me_unknown = id.is_err();
        match id {
            Ok(id) => self.me = id,
            Err(err) => self.warn(format!(
                "Own agent id unavailable: {err}. Sent messages do not show as →."
            )),
        }
    }
    /// Set a status line that reports an error or a refusal. It shows in red.
    pub(super) fn warn(&mut self, text: String) {
        self.alert.clone_from(&text);
        self.status = text;
    }
    pub(super) fn status_style(&self) -> Style {
        if !self.alert.is_empty() && self.status == self.alert {
            bold(Color::Red)
        } else {
            Style::default()
        }
    }
}
