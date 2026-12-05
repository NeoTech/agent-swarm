//! Terminal escape sequences of the console (NeoTech/agent-swarm#312): OSC 52 copy and OSC 8 hyperlinks from the public XTerm "Operating System Commands" and the OSC 8 hyperlink note; base64 of RFC 4648.
use ratatui::{
    buffer::{Buffer, Cell},
    text::Span,
};
use std::io::Write;

/// True when the environment does not name a terminal that drops OSC 52 and OSC 8. No query
/// can ask a terminal, so the console also keeps the text on the screen.
pub(super) fn capable(env: &dyn Fn(&str) -> Option<String>) -> bool {
    let set = |name: &str| env(name).filter(|value| !value.is_empty());
    if set("TERM_PROGRAM").as_deref() == Some("Apple_Terminal") {
        return false;
    }
    match set("TERM") {
        // GNU screen does not pass these sequences. tmux names itself screen too.
        Some(term) if term.starts_with("screen") => set("TMUX").is_some(),
        Some(term) => term != "dumb" && term != "linux",
        // Windows Terminal sets no TERM. An older Windows console would print the sequence.
        None => set("WT_SESSION").is_some() || set("TERM_PROGRAM").is_some(),
    }
}

fn base64(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let at = |index: usize| u32::from(chunk.get(index).copied().unwrap_or(0));
        let group = at(0) << 16 | at(1) << 8 | at(2);
        for index in 0..4 {
            if index <= chunk.len() {
                let six = (group >> (18 - 6 * index)) & 63;
                out.push(char::from(SET[six as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// OSC 52: put `text` on the clipboard. The payload is base64, so the text cannot end the
/// sequence.
pub(super) fn copy(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", base64(text.as_bytes()))
}

/// A part of a URL that is on the screen, at one position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Spot {
    pub x: u16,
    pub y: u16,
    pub text: String,
    pub url: String,
}

/// One cell to write again: its column, its row and its content.
pub(super) type Stale = (u16, u16, Cell);

/// The cells of `screen` that had a link of `old` and have none of `new`. Each must be written
/// again, or the terminal keeps the old link on it.
pub(super) fn stale(old: &[Spot], new: &[Spot], screen: &Buffer) -> Vec<Stale> {
    let columns = |text: &str| u16::try_from(Span::raw(text).width()).unwrap_or(u16::MAX);
    let covers = |spots: &[Spot], x: u16, y: u16| {
        spots
            .iter()
            .any(|spot| spot.y == y && x >= spot.x && x - spot.x < columns(&spot.text))
    };
    let area = screen.area;
    let mut rows: Vec<u16> = old.iter().map(|spot| spot.y).collect();
    rows.sort_unstable();
    rows.dedup();
    let mut cells = Vec::new();
    for y in rows
        .into_iter()
        .filter(|y| (area.top()..area.bottom()).contains(y))
    {
        let mut x = area.left();
        while x < area.right() {
            let cell = &screen[(x, y)];
            // A wide glyph also takes the next cell, which must not be written alone.
            let wide = columns(cell.symbol()).max(1);
            let mut part = x..x.saturating_add(wide);
            if part.clone().any(|at| covers(old, at, y)) && !part.any(|at| covers(new, at, y)) {
                cells.push((x, y, cell.clone()));
            }
            x = x.saturating_add(wide);
        }
    }
    cells
}

/// OSC 8: write each part of a URL again, as a hyperlink, over the same cells.
pub(super) fn link(out: &mut impl Write, spots: &[Spot]) -> std::io::Result<()> {
    for spot in spots {
        // CSI "row;column H", counted from 1. Written here, so that each system writes the same.
        let (row, column) = (u32::from(spot.y) + 1, u32::from(spot.x) + 1);
        write!(out, "\x1b[{row};{column}H")?;
        write!(out, "\x1b]8;;{}\x1b\\{}\x1b]8;;\x1b\\", spot.url, spot.text)?;
    }
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_gives_the_vectors_of_rfc_4648() {
        for (text, want) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(text.as_bytes()), want);
        }
        assert_eq!(base64(&[0xff, 0xfe, 0xfd]), "//79");
    }

    #[test]
    fn only_a_capable_terminal_gets_the_sequences() {
        let with = |pairs: &'static [(&'static str, &'static str)]| {
            capable(&move |name| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_owned())
            })
        };
        assert!(with(&[("TERM", "xterm-256color")]));
        assert!(with(&[("TERM", "screen-256color"), ("TMUX", "/tmp/t")]));
        assert!(with(&[("WT_SESSION", "1")]));
        assert!(!with(&[]));
        assert!(!with(&[("TERM", "dumb")]));
        assert!(!with(&[("TERM", "linux")]));
        assert!(!with(&[("TERM", "screen")]));
        assert!(!with(&[
            ("TERM", "xterm"),
            ("TERM_PROGRAM", "Apple_Terminal")
        ]));
    }

    #[test]
    fn a_cell_that_loses_its_link_is_written_again() {
        let spot = |x, y, text: &str| Spot {
            x,
            y,
            text: text.into(),
            url: "https://example".into(),
        };
        let screen = Buffer::with_lines(["abcdefgh", "ab漢efgh"]);
        let at = |old: &[Spot], new: &[Spot]| -> Vec<(u16, u16, String)> {
            stale(old, new, &screen)
                .into_iter()
                .map(|(x, y, cell)| (x, y, cell.symbol().to_owned()))
                .collect()
        };
        let cell = |x, y, symbol: &str| (x, y, symbol.to_owned());
        // The same link: nothing to write.
        assert!(at(&[spot(2, 0, "cde")], &[spot(2, 0, "cde")]).is_empty());
        // A shorter link leaves its last cell.
        assert_eq!(
            at(&[spot(2, 0, "cde")], &[spot(2, 0, "cd")]),
            [cell(4, 0, "e")]
        );
        // A link that went away leaves each old cell; a wide glyph is one write.
        assert_eq!(
            at(&[spot(3, 1, "xy")], &[]),
            [cell(2, 1, "漢"), cell(4, 1, "e")]
        );
        // A link that moved to a different row.
        assert_eq!(
            at(&[spot(0, 0, "ab")], &[spot(0, 1, "ab")]),
            [cell(0, 0, "a"), cell(1, 0, "b")]
        );
        // A row outside the screen after a resize is not read.
        assert!(at(&[spot(0, 9, "ab")], &[]).is_empty());
    }

    #[test]
    fn a_link_writes_osc_8_at_the_position_of_the_text() {
        let mut out = Vec::new();
        let spot = Spot {
            x: 2,
            y: 3,
            text: "https://e".into(),
            url: "https://example".into(),
        };
        link(&mut out, &[spot]).unwrap();
        let text = String::from_utf8(out).unwrap();
        let want = "\x1b]8;;https://example\x1b\\https://e\x1b]8;;\x1b\\";
        assert_eq!(text, format!("\x1b[4;3H{want}"));
    }
}
