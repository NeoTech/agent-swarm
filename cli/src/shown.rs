//! The text that a command prints (NeoTech/agent-swarm#657): a control character is shown as `\uXXXX` and is not sent to the terminal; the escape form of RFC 8259 (section 7), the control characters of ECMA-48 and the bidirectional controls of UAX #9.

use std::borrow::Cow;
use std::io::{self, Write};

/// True for a character that a terminal can obey, or that moves the text next
/// to it: a control character except the line end and the tab, U+2028 and
/// U+2029, and the bidirectional embeddings, overrides and isolates.
pub fn is_hidden(c: char) -> bool {
    (c.is_control() && c != '\n' && c != '\t')
        || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// `text` with each hidden character as `\uXXXX`. In a line of JSON such a
/// character is only in a string, so the JSON value stays the same.
pub fn shown(text: &str) -> Cow<'_, str> {
    if !text.contains(is_hidden) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        if is_hidden(c) {
            out.push_str(&format!("\\u{:04x}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

/// A writer that sends `shown` text to `inner`. The console and `coor wrap`
/// do not use it: they draw on the terminal.
pub struct Shown<W: Write> {
    inner: W,
    /// The start of a character whose other bytes come with the next write.
    part: Vec<u8>,
}

impl<W: Write> Shown<W> {
    pub fn new(inner: W) -> Shown<W> {
        Shown {
            inner,
            part: Vec::new(),
        }
    }
}

impl<W: Write> Write for Shown<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let joined;
        let mut rest = if self.part.is_empty() {
            buf
        } else {
            joined = [self.part.as_slice(), buf].concat();
            self.part.clear();
            joined.as_slice()
        };
        let mut text = String::new();
        while !rest.is_empty() {
            match std::str::from_utf8(rest) {
                Ok(good) => {
                    text.push_str(good);
                    break;
                }
                Err(err) => {
                    let (good, bad) = rest.split_at(err.valid_up_to());
                    text.push_str(&String::from_utf8_lossy(good));
                    let Some(length) = err.error_len() else {
                        self.part = bad.to_vec();
                        break;
                    };
                    text.push(char::REPLACEMENT_CHARACTER);
                    rest = &bad[length..];
                }
            }
        }
        self.inner.write_all(shown(&text).as_bytes())?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// The stdout of a command. The lock is held until the value is dropped.
pub fn stdout() -> Shown<io::StdoutLock<'static>> {
    Shown::new(io::stdout().lock())
}

/// The stderr of a command.
pub fn stderr() -> Shown<io::Stderr> {
    Shown::new(io::stderr())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ODD: &str = "a\u{1b}[2J\u{9b}31m\u{9d}0;t\u{9c}\u{7f}\u{85}\u{2028}\u{202e}\u{2066}z\r";

    #[test]
    fn a_control_character_is_shown_and_other_text_stays() {
        assert_eq!(
            shown(ODD),
            "a\\u001b[2J\\u009b31m\\u009d0;t\\u009c\\u007f\\u0085\\u2028\\u202e\\u2066z\\u000d"
        );
        for text in ["", "one\ttwo\n", "\u{e9}\u{65e5}\u{1f468}\u{200d}\u{1f469}"] {
            assert!(matches!(shown(text), Cow::Borrowed(same) if same == text));
        }
    }

    #[test]
    fn a_json_line_keeps_its_value() {
        let value = serde_json::json!({"body": ODD, "seq": 1});
        let line = value.to_string();
        let printed = shown(&line);
        assert!(!printed.contains(is_hidden), "{printed}");
        let read: serde_json::Value = serde_json::from_str(&printed).unwrap();
        assert_eq!(read, value);
    }

    #[test]
    fn the_writer_keeps_a_character_that_comes_in_two_writes() {
        let mut out = Shown::new(Vec::new());
        for byte in "\u{e9}\u{9b}\u{1f469}\n".as_bytes() {
            out.write_all(&[*byte]).unwrap();
        }
        out.write_all(b"x\xffy\n").unwrap();
        out.flush().unwrap();
        assert_eq!(
            String::from_utf8(out.inner).unwrap(),
            "\u{e9}\\u009b\u{1f469}\nx\u{fffd}y\n"
        );
    }
}
