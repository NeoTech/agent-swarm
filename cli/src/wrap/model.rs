//! The screen model of `coor wrap` (NeoTech/agent-swarm#446): a copy of the screen of the tool that can fail with no effect on the pass-through; uses the vt100 crate (ECMA-48).

use std::panic::{catch_unwind, AssertUnwindSafe};

use super::screen::{self, Field, Profile};

/// The smallest screen that gets a model, as (columns, rows). `vt100` panics
/// on a wide character at 1 column, and no input field fits in less.
const MIN_SIZE: (u16, u16) = (10, 2);

/// The size to use: `None` for a terminal that reports no size (0).
pub fn usable(size: Option<(u16, u16)>) -> Option<(u16, u16)> {
    size.filter(|(cols, rows)| *cols > 0 && *rows > 0)
}

/// The mark for text behind the edge. A new drawing of the row removes it.
const CUT: char = '>';

/// What the screen shows. With no parser (a screen that is too small, or a
/// failure) no input field shows, so nothing is typed.
pub struct Model {
    parser: Option<vt100::Parser>,
    /// Reads the same output, only for the paste mode (#585). Its size never
    /// changes, so a resize cannot cut a sequence that comes in two reads.
    modes: vt100::Parser,
    failed: bool,
}

impl Model {
    /// An empty screen of this size, as (columns, rows).
    pub fn new(size: (u16, u16)) -> Model {
        Model {
            parser: screen_parser(size),
            modes: modes_parser(),
            failed: false,
        }
    }

    /// Change the size and keep the text that fits: a tool can draw nothing
    /// after a resize (Claude Code, measured on 2026-12-12, when only the
    /// height grows). `Screen::set_size` is not used: it can cut a wide character
    /// at the new edge, and a later output then panics.
    ///
    /// A resize never makes a field empty: text or a dialog behind the new
    /// edge is still there. The field stays blocked until the tool draws it.
    pub fn resize(&mut self, size: (u16, u16), profile: Option<&Profile>) {
        let old = self.parser.take();
        self.parser = screen_parser(size);
        let Some(old) = old else {
            return;
        };
        self.guard(|parser| copy(old.screen(), parser));
        if let Some(profile) = profile {
            let before = screen::field(old.screen(), profile);
            if before != Field::Empty && self.field(profile) == Field::Empty {
                // For example a cut dialog: only a new drawing is a proof.
                // Only the screen parser gets the clear: the mode parser
                // can hold a cut mode change of the tool (#587).
                self.guard(|parser| parser.process(b"\x1b[2J"));
            }
        }
    }

    /// Take the output of the tool.
    pub fn process(&mut self, bytes: &[u8]) {
        self.guard(|parser| parser.process(bytes));
        let modes = &mut self.modes;
        if catch_unwind(AssertUnwindSafe(|| modes.process(bytes))).is_err() {
            // The mode is not known now: off, and no typing until a resize.
            self.modes = modes_parser();
            self.parser = None;
            self.failed = true;
        }
    }

    /// Use the parser. A panic of it ends the model until the next resize,
    /// not the thread of the caller.
    fn guard(&mut self, work: impl FnOnce(&mut vt100::Parser)) {
        let Some(parser) = self.parser.as_mut() else {
            return;
        };
        if catch_unwind(AssertUnwindSafe(|| work(parser))).is_err() {
            self.parser = None;
            self.failed = true;
        }
    }

    /// The input field as the screen shows it.
    pub fn field(&self, profile: &Profile) -> Field {
        self.read(profile).0
    }

    /// The input field and its text with no whitespace (`screen::read`).
    pub fn read(&self, profile: &Profile) -> (Field, String) {
        self.parser
            .as_ref()
            .map_or((Field::Absent, String::new()), |parser| {
                screen::read(parser.screen(), profile)
            })
    }

    /// True while the tool has bracketed paste (mode 2004) on (#585). A resize
    /// or a missing screen model does not change it.
    pub fn bracketed_paste(&self) -> bool {
        self.modes.screen().bracketed_paste()
    }

    /// The form of the lower rows for the trace, with no text (#476).
    pub fn shape(&self, profile: &Profile) -> String {
        self.parser.as_ref().map_or_else(
            || "no screen model".to_string(),
            |parser| screen::shape(parser.screen(), profile),
        )
    }

    /// True one time after each failure, for the log.
    pub fn take_failure(&mut self) -> bool {
        std::mem::take(&mut self.failed)
    }
}

/// The parser of the screen, or `None` for a screen that is too small.
fn screen_parser((cols, rows): (u16, u16)) -> Option<vt100::Parser> {
    let fits = cols >= MIN_SIZE.0 && rows >= MIN_SIZE.1;
    fits.then(|| vt100::Parser::new(rows, cols, 0))
}

/// The parser of the paste mode: a small screen that nothing reads.
fn modes_parser() -> vt100::Parser {
    vt100::Parser::new(MIN_SIZE.1, MIN_SIZE.0, 0)
}

/// Draw the rows of the old screen on the empty new one, from the top left.
/// A wide character that the new edge cuts is left out. A row that loses text
/// at the edge gets `CUT` in its last column, so it does not look empty.
fn copy(old: &vt100::Screen, new: &mut vt100::Parser) {
    let (rows, cols) = new.screen().size();
    if old.alternate_screen() {
        new.process(b"\x1b[?1049h");
    }
    for row in 0..rows.min(old.size().0) {
        let cut = old.cell(row, cols - 1).is_some_and(vt100::Cell::is_wide);
        let width = cols - u16::from(cut);
        if let Some(text) = old.rows_formatted(0, width).nth(usize::from(row)) {
            new.process(format!("\x1b[m\x1b[{};1H", row + 1).as_bytes());
            new.process(&text);
        }
        let text_at = |col| old.cell(row, col).is_some_and(screen::is_text);
        if (width..old.size().1).any(text_at) && (cut || !text_at(cols - 1)) {
            new.process(format!("\x1b[m\x1b[{};{cols}H{CUT}", row + 1).as_bytes());
        }
    }
    let (row, col) = old.cursor_position();
    new.process(format!("\x1b[{};{}H", row + 1, col + 1).as_bytes());
    new.process(&old.attributes_formatted());
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
