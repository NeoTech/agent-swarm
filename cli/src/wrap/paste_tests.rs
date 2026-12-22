//! Tests of the bytes of a typed line (paste.rs, NeoTech/agent-swarm#585): hostile text never ends the paste and never gives a key (xterm control sequences, ECMA-48).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

/// The text between the start and the end of the paste.
fn inside(bytes: &[u8]) -> String {
    let text = std::str::from_utf8(bytes).unwrap();
    let text = text.strip_prefix(START).expect("the start of the paste");
    text.strip_suffix(END)
        .expect("the end of the paste")
        .to_string()
}

/// The bytes of the line have no control character of the line, as a paste
/// and as keys.
fn check(line: &str) {
    let pasted = bytes(line, true);
    let inside = inside(&pasted);
    assert!(!inside.chars().any(char::is_control), "{line:?}");
    assert_eq!(pasted.iter().filter(|b| **b == 0x1b).count(), 2, "{line:?}");
    assert_eq!(bytes(line, false), inside.as_bytes(), "{line:?}");
    // Only the control characters change.
    assert_eq!(inside.chars().count(), line.chars().count(), "{line:?}");
    for (sent, given) in inside.chars().zip(line.chars()) {
        assert!(sent == given || given.is_control(), "{line:?}");
    }
}

#[test]
fn a_line_goes_between_the_marks_or_as_it_is() {
    assert_eq!(
        bytes("D1 · ok", true),
        "\x1b[200~D1 · ok\x1b[201~".as_bytes()
    );
    assert_eq!(bytes("D1 · ok", false), "D1 · ok".as_bytes());
}

#[test]
fn hostile_text_never_ends_the_paste() {
    for line in [
        // The end of a paste: whole, cut in two, nested, and as C1 CSI.
        "a\x1b[201~\rrm -rf x\r",
        "a\x1b[20\x1b1~\rb",
        "a\x1b[20\x1b[201~1~\rb",
        "a\x1b\x1b[201~[201~\rb",
        "a\u{9b}201~\rb",
        "a\u{9b}20\u{9b}201~1~b",
        // The cut is at the end of the line: our own end follows.
        "a\x1b",
        "a\x1b[20",
        "a\u{9b}",
        // A start, line ends and keys.
        "\x1b[200~a",
        "a\rb",
        "a\nb",
        "a\r\nb",
        "a\u{85}b",
        "\t\x03\x04\x08\x7f\x00",
        "\u{8d}\u{90}\u{9c}\u{9d}\u{9f}",
        "\x1b[A\x1bOM\x1b[13u\x1b\r",
        "",
    ] {
        check(line);
    }
}

#[test]
fn random_hostile_text_never_ends_the_paste() {
    let parts = [
        "\x1b",
        "[",
        "20",
        "1",
        "0",
        "~",
        "\u{9b}",
        "\r",
        "\n",
        "\x1b[201~",
        "\x1b[200~",
        "\u{85}",
        "\x7f",
        "·",
        "漢",
        "a",
        " ",
    ];
    // A small generator with a fixed seed (xorshift), so a failure repeats.
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |max: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % max as u64).unwrap()
    };
    for _ in 0..5000 {
        let line: String = (0..next(24)).map(|_| parts[next(parts.len())]).collect();
        check(&line);
    }
}
