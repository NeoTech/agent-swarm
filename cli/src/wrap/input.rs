//! The input classifier of `coor wrap` (NeoTech/agent-swarm#459): it reads the bytes from the terminal of the user and tells a key of the user from a report or an answer of the terminal; the sequence forms come from ECMA-48 and the public xterm "Control Sequences" document.
//!
//! The classifier only decides. Each byte still goes to the tool unchanged.
//! When a sequence is not clear, it counts as a key: a false key only stops
//! one Enter (the behaviour of 0.1.14), but a false "not a key" can let Enter
//! go out after a real key of the user.

use std::time::{Duration, Instant};

#[path = "input_kind.rs"]
mod kind;

pub use kind::Kind;
use kind::{csi_kind, numbers, CsiKind};

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
/// The most parameter and intermediate bytes of a CSI or SS3 sequence.
const MAX_CSI: usize = 64;
/// The most bytes of a DCS, OSC, APC, PM or SOS string.
const MAX_STRING: usize = 4096;
/// The start of a bracketed paste.
const PASTE_START: &[u8] = b"\x1b[200~";
/// The end of a bracketed paste.
const PASTE_END: &[u8] = b"\x1b[201~";
/// The bytes of a start mark (`ESC [ 2`) that hold the lines of coor (#587).
const HOLD_AT: usize = 3;
/// The least time between two trace lines of one kind.
pub const TRACE_GAP: Duration = Duration::from_secs(1);

/// One escape sequence that was read: its kind and its shape (the
/// introducer, the private marker, the first parameter and the final byte).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sequence {
    pub kind: Kind,
    pub shape: String,
}

/// What one read had.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The last key of the user in the read. `None`: no key.
    pub key: Option<Kind>,
    /// The escape sequences that ended in the read, keys and reports.
    pub sequences: Vec<Sequence>,
}

impl Seen {
    fn key(&mut self, kind: Kind) {
        self.key = Some(kind);
    }

    fn sequence(&mut self, kind: Kind, shape: String) {
        if kind.is_key() {
            self.key(kind);
        }
        self.sequences.push(Sequence { kind, shape });
    }
}

#[derive(Debug, Default)]
struct Csi {
    prefix: Option<u8>,
    params: Vec<u8>,
    inter: Vec<u8>,
}

#[derive(Debug)]
struct Str {
    kind: Kind,
    intro: u8,
    len: usize,
    esc: bool,
    /// The leading digits of an OSC string (its number).
    head: String,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Ground,
    Esc,
    Csi(Csi),
    Ss3(usize),
    Str(Str),
    /// An X10 mouse report: the bytes that still come.
    X10(u8),
    /// In a bracketed paste: the bytes of its end that matched.
    Paste(usize),
}

/// The streaming classifier. It keeps its state from one read to the next.
#[derive(Debug, Default)]
pub struct Input {
    state: State,
    paste: OpenPaste,
}

/// Is a paste of the user open (#585)? This looks only for the two marks.
/// The tool reads one stream of bytes, so a mark that is cut between two
/// reads counts, also where `State` takes the cut for an Escape key.
#[derive(Debug, Default)]
struct OpenPaste {
    open: bool,
    /// The bytes of the next mark that matched.
    matched: usize,
}

impl OpenPaste {
    fn step(&mut self, b: u8) {
        let mark = if self.open { PASTE_END } else { PASTE_START };
        self.matched = if mark.get(self.matched) == Some(&b) {
            self.matched + 1
        } else {
            usize::from(b == ESC)
        };
        if self.matched == mark.len() {
            self.open = !self.open;
            self.matched = 0;
        }
    }
}

impl Input {
    /// True: a paste of the user started and its end did not come yet. A
    /// start mark that a read cuts after `ESC [ 2` also counts (#587): the tool
    /// has its first part. A cut after `ESC` or `ESC [` does not: that is the
    /// Escape key or Alt+`[`, and a hold would last until the next key.
    pub fn paste_open(&self) -> bool {
        self.paste.open || self.paste_mark()
    }

    /// True: the hold of [`Self::paste_open`] comes only from a cut start
    /// mark. The next bytes can also make a report (`ESC [ 2 0 ; 5 R`), which
    /// is no key: Enter waits for them and is not stopped (#587).
    pub fn paste_mark(&self) -> bool {
        !self.paste.open && self.paste.matched >= HOLD_AT
    }

    /// Read the bytes of one read.
    pub fn feed(&mut self, bytes: &[u8]) -> Seen {
        let mut seen = Seen::default();
        for &b in bytes {
            self.paste.step(b);
            // A byte that ends a broken sequence is read again from the ground.
            while !self.step(b, &mut seen) {}
        }
        // A read that ends after ESC is the Escape key: a terminal writes a
        // report in one write, and a lone Escape must stop Enter. A string
        // introducer with nothing after it is an Alt key for the same
        // reason: a string state would hide the next keys of the user. A
        // read that ends after `ESC [` or `ESC O` is Alt+`[` or Alt+`O` (#453):
        // the CSI state would hide the digits of the next keys.
        match &self.state {
            State::Esc => {
                seen.key(Kind::Escape);
                self.state = State::Ground;
            }
            State::Str(s) if s.len == 0 => {
                seen.key(Kind::Alt);
                self.state = State::Ground;
            }
            State::Csi(c) if c.prefix.is_none() && c.params.is_empty() && c.inter.is_empty() => {
                seen.key(Kind::Alt);
                self.state = State::Ground;
            }
            State::Ss3(0) => {
                seen.key(Kind::Alt);
                self.state = State::Ground;
            }
            _ => {}
        }
        seen
    }

    /// Read one byte. `false`: read the byte again in the new state.
    fn step(&mut self, b: u8, seen: &mut Seen) -> bool {
        match std::mem::take(&mut self.state) {
            State::Ground => match b {
                ESC => self.state = State::Esc,
                0x00..=0x1f | 0x7f => seen.key(Kind::Control),
                _ => seen.key(Kind::Text),
            },
            State::Esc => self.state = escape(b, seen),
            State::Csi(csi) => return self.csi(csi, b, seen),
            State::Ss3(n) => match b {
                0x30..=0x3f if n < MAX_CSI => self.state = State::Ss3(n + 1),
                0x40..=0x7e => seen.sequence(Kind::KeySequence, format!("ESC O {}", b as char)),
                _ => {
                    seen.key(Kind::Broken);
                    return false;
                }
            },
            State::Str(s) => return self.string(s, b, seen),
            State::X10(left) => {
                if b < 0x20 {
                    seen.key(Kind::Broken);
                    return false;
                }
                if left > 1 {
                    self.state = State::X10(left - 1);
                } else {
                    seen.sequence(Kind::Mouse, "ESC [ M …".into());
                }
            }
            State::Paste(matched) => {
                seen.key(Kind::Paste);
                let matched = if PASTE_END.get(matched) == Some(&b) {
                    matched + 1
                } else {
                    usize::from(b == ESC)
                };
                if matched < PASTE_END.len() {
                    self.state = State::Paste(matched);
                }
            }
        }
        true
    }

    fn csi(&mut self, mut csi: Csi, b: u8, seen: &mut Seen) -> bool {
        if csi.params.len() + csi.inter.len() >= MAX_CSI {
            seen.key(Kind::Broken);
            return false;
        }
        match b {
            0x3c..=0x3f if csi.prefix.is_none() && csi.params.is_empty() => csi.prefix = Some(b),
            0x30..=0x3f if csi.inter.is_empty() => csi.params.push(b),
            0x20..=0x2f => csi.inter.push(b),
            0x40..=0x7e => {
                self.finish_csi(&csi, b, seen);
                return true;
            }
            _ => {
                seen.key(Kind::Broken);
                return false;
            }
        }
        self.state = State::Csi(csi);
        true
    }

    fn finish_csi(&mut self, csi: &Csi, fin: u8, seen: &mut Seen) {
        let params = numbers(&csi.params);
        let kind = match csi_kind(csi, &params, fin) {
            CsiKind::X10 => {
                self.state = State::X10(3);
                return;
            }
            CsiKind::PasteStart => {
                self.state = State::Paste(0);
                Kind::Paste
            }
            CsiKind::Done(kind) => kind,
        };
        let mut shape = String::from("ESC [");
        if let Some(prefix) = csi.prefix {
            shape.push(' ');
            shape.push(prefix as char);
        }
        // A report shows its first number (it tells `48 t` from `8 t`);
        // a key shows none.
        match params.first() {
            Some(Some(n)) if !kind.is_key() => shape.push_str(&format!(" {n}")),
            _ => {}
        }
        if params.len() > usize::from(!kind.is_key()) {
            shape.push_str(" …");
        }
        for &i in &csi.inter {
            shape.push(' ');
            shape.push(i as char);
        }
        shape.push(' ');
        shape.push(fin as char);
        seen.sequence(kind, shape);
    }

    fn string(&mut self, mut s: Str, b: u8, seen: &mut Seen) -> bool {
        if s.esc {
            seen.sequence(s.kind, string_shape(&s));
            if b == b'\\' {
                return true;
            }
            // A different sequence starts: read the byte after its ESC.
            self.state = State::Esc;
            return false;
        }
        // No answer starts so (also no empty answer: `ESC` or `BEL` at
        // once): the introducer was an Alt key, and the byte is read again
        // from the ground as a key of its own (#453).
        if s.len == 0 && !answer_start(s.intro, b) {
            seen.key(Kind::Alt);
            return false;
        }
        match b {
            BEL => seen.sequence(s.kind, string_shape(&s)),
            ESC => {
                s.esc = true;
                self.state = State::Str(s);
            }
            // No answer has a control byte: it is a key of the user.
            0x00..=0x1f | 0x7f => {
                seen.key(Kind::Broken);
                return false;
            }
            _ if s.len >= MAX_STRING => seen.key(Kind::Broken),
            _ => {
                if s.kind == Kind::OscAnswer && s.len == s.head.len() && b.is_ascii_digit() {
                    s.head.push(b as char);
                }
                s.len += 1;
                self.state = State::Str(s);
            }
        }
        true
    }
}

/// The byte after ESC.
fn escape(b: u8, seen: &mut Seen) -> State {
    let string = |kind, intro| {
        State::Str(Str {
            kind,
            intro,
            len: 0,
            esc: false,
            head: String::new(),
        })
    };
    match b {
        b'[' => State::Csi(Csi::default()),
        b'O' => State::Ss3(0),
        b'P' => string(Kind::DcsAnswer, b),
        b']' => string(Kind::OscAnswer, b),
        b'_' | b'^' | b'X' => string(Kind::StringAnswer, b),
        ESC => {
            seen.key(Kind::Escape);
            State::Esc
        }
        _ => {
            seen.key(Kind::Alt);
            State::Ground
        }
    }
}

/// True when the byte can be the first byte of a string answer of a
/// terminal, after its introducer (#453). The forms are the answers in
/// input_tests.rs: an OSC answer starts with its number (`OSC 11 ;`), a DCS
/// answer with a digit (DECRQSS `DCS 1 $ r`) or `>` (XTVERSION `DCS > |`),
/// an APC answer with `G` (a graphics answer). No PM or SOS answer is known.
/// Each other first byte counts as a key: the safe side of the rules of #459.
fn answer_start(intro: u8, b: u8) -> bool {
    match intro {
        b']' => b.is_ascii_digit(),
        b'P' => b.is_ascii_digit() || b == b'>',
        b'_' => b == b'G',
        _ => false,
    }
}

fn string_shape(s: &Str) -> String {
    let mut shape = format!("ESC {}", s.intro as char);
    if !s.head.is_empty() {
        shape.push(' ');
        shape.push_str(&s.head);
    }
    shape.push_str(" …");
    shape
}

/// At most one trace line for each kind in `TRACE_GAP`.
#[derive(Debug, Default)]
pub struct TraceGate {
    last: Vec<(Kind, Instant)>,
}

impl TraceGate {
    /// True when a line of this kind can go to the log now.
    pub fn admit(&mut self, kind: Kind, now: Instant) -> bool {
        match self.last.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, at)) if now.saturating_duration_since(*at) < TRACE_GAP => false,
            Some((_, at)) => {
                *at = now;
                true
            }
            None => {
                self.last.push((kind, now));
                true
            }
        }
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
