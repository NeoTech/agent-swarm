//! The kinds of input of `coor wrap` (NeoTech/agent-swarm#459): the key and report forms of the CSI sequences, from ECMA-48 and the public xterm "Control Sequences" document.

use super::Csi;

/// The kind of one input. The first seven are keys of the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Text,
    Control,
    Escape,
    Alt,
    KeySequence,
    Paste,
    /// A sequence that stopped before its end. It counts as a key.
    Broken,
    Focus,
    Mouse,
    CursorReport,
    DeviceAttributes,
    ModeReport,
    KeyboardFlags,
    WindowReport,
    StatusReport,
    /// A different answer with a private marker (`?`, `>`, `=`).
    TerminalReport,
    OscAnswer,
    DcsAnswer,
    /// An APC, PM or SOS string.
    StringAnswer,
}

impl Kind {
    /// True for a key of the user.
    pub fn is_key(self) -> bool {
        matches!(
            self,
            Kind::Text
                | Kind::Control
                | Kind::Escape
                | Kind::Alt
                | Kind::KeySequence
                | Kind::Paste
                | Kind::Broken
        )
    }

    /// The name for the log. It never has text of the user.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Control => "a control key",
            Kind::Escape => "the Escape key",
            Kind::Alt => "an Alt key",
            Kind::KeySequence => "a key sequence",
            Kind::Paste => "a paste",
            Kind::Broken => "an incomplete sequence",
            Kind::Focus => "focus report",
            Kind::Mouse => "mouse report",
            Kind::CursorReport => "cursor position report",
            Kind::DeviceAttributes => "device attributes",
            Kind::ModeReport => "mode report",
            Kind::KeyboardFlags => "keyboard flags",
            Kind::WindowReport => "window report",
            Kind::StatusReport => "status report",
            Kind::TerminalReport => "terminal report",
            Kind::OscAnswer => "OSC answer",
            Kind::DcsAnswer => "DCS answer",
            Kind::StringAnswer => "APC, PM or SOS answer",
        }
    }
}

/// The numbers of the parameters, split at `;`. `None`: empty or not a number.
pub(super) fn numbers(params: &[u8]) -> Vec<Option<u32>> {
    if params.is_empty() {
        return Vec::new();
    }
    params
        .split(|&b| b == b';')
        .map(|p| std::str::from_utf8(p).ok().and_then(|p| p.parse().ok()))
        .collect()
}

pub(super) enum CsiKind {
    Done(Kind),
    X10,
    PasteStart,
}

/// The kind of one CSI sequence.
pub(super) fn csi_kind(csi: &Csi, params: &[Option<u32>], fin: u8) -> CsiKind {
    let mode_report = csi.inter == b"$" && fin == b'y';
    let kind = match (csi.prefix, fin) {
        (Some(b'<'), b'M' | b'm') => Kind::Mouse,
        (Some(_), b'c') => Kind::DeviceAttributes,
        (Some(_), b'y') if mode_report => Kind::ModeReport,
        (Some(b'?'), b'u') => Kind::KeyboardFlags,
        (Some(_), b'R') => Kind::CursorReport,
        (Some(_), b'n') => Kind::StatusReport,
        // No key form has a private marker: each one is an answer.
        (Some(_), _) => Kind::TerminalReport,
        (None, _) if mode_report => Kind::ModeReport,
        (None, _) if !csi.inter.is_empty() => Kind::KeySequence,
        (None, b'I' | b'O') if params.is_empty() => Kind::Focus,
        (None, b'M') if params.is_empty() => return CsiKind::X10,
        // The urxvt form: button, column and row.
        (None, b'M') if params.len() == 3 => Kind::Mouse,
        // xterm sends a modified F3 as `CSI 1 ; <modifier> R`, the same form
        // as a cursor report at row 1. That form counts as a key.
        (None, b'R') if params.len() == 2 => match params {
            [Some(1), Some(2..=16)] => Kind::KeySequence,
            _ => Kind::CursorReport,
        },
        (None, b't') => Kind::WindowReport,
        (None, b'n') if !params.is_empty() => Kind::StatusReport,
        (None, b'~') if params == [Some(200)] => return CsiKind::PasteStart,
        // Arrows, Home, End, function keys, `CSI … ~`, CSI-u keys and each
        // unknown final byte.
        _ => Kind::KeySequence,
    };
    CsiKind::Done(kind)
}
