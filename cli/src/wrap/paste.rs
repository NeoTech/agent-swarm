//! The bytes of one typed line of `coor wrap` (NeoTech/agent-swarm#585): a bracketed paste (xterm control sequences, mode 2004) or plain keys, with no control character of the line in either; the rules are in docs/decisions/585-wrap-bracketed-paste.md.

/// The start of a bracketed paste. Only this file writes it to the tool.
pub const START: &str = "\x1b[200~";
/// The end of a bracketed paste.
pub const END: &str = "\x1b[201~";

/// The line with a space in place of each control character: C0 (`ESC`, CR,
/// LF and Tab too), DEL and C1 (U+009B, the one-character CSI, too). The end
/// of a paste, Enter and each other key code need one of these characters,
/// so the text of a message cannot give one. Each character is checked by
/// itself: a sequence that is cut in two or nested leaves no `ESC` either.
pub fn no_control(line: &str) -> String {
    line.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// The bytes that go to the tool for the line, without Enter. The control
/// characters are removed here too, so that no caller can forget it.
pub fn bytes(line: &str, paste: bool) -> Vec<u8> {
    let line = no_control(line);
    if paste {
        format!("{START}{line}{END}").into_bytes()
    } else {
        line.into_bytes()
    }
}

#[cfg(test)]
#[path = "paste_tests.rs"]
mod tests;
