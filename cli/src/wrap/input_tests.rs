//! Tests of the input classifier of `coor wrap` (NeoTech/agent-swarm#459): each key form and each report form of the xterm "Control Sequences" document, whole and split at each byte.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use super::{Input, Kind, Seen, TraceGate};

/// The reports and answers of a terminal: no key of the user.
const REPORTS: &[(&str, &[u8], Kind)] = &[
    ("focus in", b"\x1b[I", Kind::Focus),
    ("focus out", b"\x1b[O", Kind::Focus),
    ("SGR mouse press", b"\x1b[<0;12;5M", Kind::Mouse),
    ("SGR mouse release", b"\x1b[<0;12;5m", Kind::Mouse),
    ("SGR wheel", b"\x1b[<65;40;20M", Kind::Mouse),
    ("X10 mouse", b"\x1b[M #!", Kind::Mouse),
    ("urxvt mouse", b"\x1b[32;12;5M", Kind::Mouse),
    ("cursor position", b"\x1b[12;3R", Kind::CursorReport),
    ("cursor position, row 1", b"\x1b[1;40R", Kind::CursorReport),
    (
        "extended cursor position",
        b"\x1b[?12;3;1R",
        Kind::CursorReport,
    ),
    (
        "primary device attributes",
        b"\x1b[?62;22;52c",
        Kind::DeviceAttributes,
    ),
    (
        "secondary device attributes",
        b"\x1b[>84;0;0c",
        Kind::DeviceAttributes,
    ),
    (
        "tertiary device attributes",
        b"\x1b[=0c",
        Kind::DeviceAttributes,
    ),
    ("DECRPM private", b"\x1b[?2026;2$y", Kind::ModeReport),
    ("DECRPM ANSI", b"\x1b[4;2$y", Kind::ModeReport),
    ("kitty keyboard flags", b"\x1b[?1u", Kind::KeyboardFlags),
    ("window size report", b"\x1b[8;24;80t", Kind::WindowReport),
    (
        "in-band resize",
        b"\x1b[48;24;80;480;960t",
        Kind::WindowReport,
    ),
    ("status report", b"\x1b[0n", Kind::StatusReport),
    ("colour scheme report", b"\x1b[?997;1n", Kind::StatusReport),
    ("XTSMGRAPHICS", b"\x1b[?2;0;960;480S", Kind::TerminalReport),
    ("XTVERSION", b"\x1bP>|tmux 3.4\x1b\\", Kind::DcsAnswer),
    ("DECRQSS", b"\x1bP1$r0;1m\x1b\\", Kind::DcsAnswer),
    (
        "OSC 11 with BEL",
        b"\x1b]11;rgb:1e1e/1e1e/1e1e\x07",
        Kind::OscAnswer,
    ),
    (
        "OSC 10 with ST",
        b"\x1b]10;rgb:ffff/ffff/ffff\x1b\\",
        Kind::OscAnswer,
    ),
    ("APC", b"\x1b_Gi=1;OK\x1b\\", Kind::StringAnswer),
];

/// Keys of the user.
const KEYS: &[(&str, &[u8], Kind)] = &[
    ("text", b"hello", Kind::Text),
    ("UTF-8 text", "åäö 漢".as_bytes(), Kind::Text),
    ("Enter", b"\r", Kind::Control),
    ("Tab", b"\t", Kind::Control),
    ("Backspace", b"\x7f", Kind::Control),
    ("Ctrl-H", b"\x08", Kind::Control),
    ("Ctrl-C", b"\x03", Kind::Control),
    ("lone Escape", b"\x1b", Kind::Escape),
    ("Escape twice", b"\x1b\x1b", Kind::Escape),
    ("Alt-x", b"\x1bx", Kind::Alt),
    ("Alt-Enter", b"\x1b\r", Kind::Alt),
    ("arrow up", b"\x1b[A", Kind::KeySequence),
    ("Home", b"\x1b[H", Kind::KeySequence),
    ("End", b"\x1b[F", Kind::KeySequence),
    ("Delete", b"\x1b[3~", Kind::KeySequence),
    ("F5", b"\x1b[15~", Kind::KeySequence),
    ("Ctrl-right", b"\x1b[1;5C", Kind::KeySequence),
    ("Shift-F3", b"\x1b[1;2R", Kind::KeySequence),
    ("SS3 F1", b"\x1bOP", Kind::KeySequence),
    ("SS3 arrow", b"\x1bOA", Kind::KeySequence),
    ("CSI-u key", b"\x1b[97;5u", Kind::KeySequence),
    (
        "CSI-u key with text",
        b"\x1b[97:65;2;65u",
        Kind::KeySequence,
    ),
    ("modifyOtherKeys", b"\x1b[27;5;13~", Kind::KeySequence),
    ("unknown final", b"\x1b[5z", Kind::KeySequence),
    ("paste", b"\x1b[200~some text\x1b[201~", Kind::Paste),
];

#[test]
fn each_report_whole_is_no_key() {
    for (name, bytes, kind) in REPORTS {
        let seen = Input::default().feed(bytes);
        assert_eq!(seen.key, None, "{name}");
        let kinds: Vec<Kind> = seen.sequences.iter().map(|s| s.kind).collect();
        assert_eq!(kinds, [*kind], "{name}");
    }
}

#[test]
fn each_key_whole_is_a_key() {
    for (name, bytes, kind) in KEYS {
        assert_eq!(Input::default().feed(bytes).key, Some(*kind), "{name}");
    }
}

/// A read that ends right after ESC, after the introducer of a string, or
/// after `ESC [` or `ESC O`, counts as a key (the safe side). Each later
/// split keeps the report.
fn safe_split(bytes: &[u8], at: usize) -> bool {
    at == 1 || (at == 2 && matches!(bytes[1], b'P' | b']' | b'_' | b'^' | b'X' | b'[' | b'O'))
}

#[test]
fn each_report_split_at_each_byte_is_no_key() {
    for (name, bytes, kind) in REPORTS {
        for at in 1..bytes.len() {
            let mut input = Input::default();
            let (first, second) = (input.feed(&bytes[..at]), input.feed(&bytes[at..]));
            if safe_split(bytes, at) {
                assert!(first.key.is_some(), "{name} split at {at}");
                continue;
            }
            assert_eq!(
                (first.key, second.key),
                (None, None),
                "{name} split at {at}"
            );
            let kinds: Vec<Kind> = [first, second]
                .iter()
                .flat_map(|s| s.sequences.iter().map(|s| s.kind))
                .collect();
            assert_eq!(kinds, [*kind], "{name} split at {at}");
        }
    }
}

#[test]
fn each_key_split_at_each_byte_is_a_key() {
    for (name, bytes, _) in KEYS {
        for at in 1..bytes.len() {
            let mut input = Input::default();
            let (first, second) = (input.feed(&bytes[..at]), input.feed(&bytes[at..]));
            assert!(
                first.key.is_some() || second.key.is_some(),
                "{name} split at {at}"
            );
        }
    }
}

#[test]
fn utf8_split_over_two_reads_is_text_in_each() {
    let bytes = "漢".as_bytes();
    let mut input = Input::default();
    assert_eq!(input.feed(&bytes[..1]).key, Some(Kind::Text));
    assert_eq!(input.feed(&bytes[1..]).key, Some(Kind::Text));
}

#[test]
fn escape_then_nothing_is_the_escape_key() {
    let mut input = Input::default();
    assert_eq!(input.feed(b"\x1b").key, Some(Kind::Escape));
    // The next read starts from the ground: `[I` is text.
    assert_eq!(input.feed(b"[I").key, Some(Kind::Text));
}

#[test]
fn a_read_that_ends_after_escape_bracket_or_escape_o_is_an_alt_key_now() {
    // #453: Alt+`[` and Alt+`O` count in their own read, not at the next byte.
    for intro in [b"\x1b[", b"\x1bO"] {
        let mut input = Input::default();
        assert_eq!(input.feed(intro).key, Some(Kind::Alt), "{intro:?}");
        // The next read starts from the ground: digits are text, not the
        // hidden parameters of a CSI sequence.
        assert_eq!(input.feed(b"12").key, Some(Kind::Text), "{intro:?}");
        assert_eq!(input.feed(b"\x1b[I").key, None, "{intro:?}");
    }
    // Inside one read the sequence is still one key sequence or report.
    assert_eq!(
        Input::default().feed(b"\x1b[A").key,
        Some(Kind::KeySequence)
    );
    assert_eq!(Input::default().feed(b"\x1b[I").key, None);
}

#[test]
fn text_directly_after_a_string_start_is_a_key() {
    // #453: Alt+Shift+P, Alt+`]`, Alt+`_`, Alt+`^` or Alt+Shift+X and then
    // text in the same read. No answer of a terminal starts so.
    for bytes in [
        b"\x1bPhello".as_slice(),
        b"\x1b]hello",
        b"\x1b_hello",
        b"\x1b^Gi=1",
        b"\x1bX1",
        b"\x1bP;x",
        b"\x1b] 11",
        // No empty answer: Alt+Shift+P and Escape, Alt+`]` and Ctrl-G,
        // Alt+Shift+P and Alt+`\`.
        b"\x1bP\x1b",
        b"\x1b]\x07",
        b"\x1bP\x1b\\",
    ] {
        let mut input = Input::default();
        let seen = input.feed(bytes);
        assert!(seen.key.is_some_and(Kind::is_key), "{bytes:?} {seen:?}");
        assert!(seen.sequences.is_empty(), "{bytes:?} {seen:?}");
        // The rest of the read was not a string: a report is no key again.
        assert_eq!(input.feed(b"\x1b[I").key, None, "{bytes:?}");
    }
    // The text after the introducer is a key of its own: the last key.
    let seen = Input::default().feed(b"\x1b]x");
    assert_eq!(seen.key, Some(Kind::Text));
}

#[test]
fn answers_with_a_known_first_byte_are_still_no_key() {
    for bytes in [
        b"\x1b]11;rgb:0/0/0\x07".as_slice(),
        b"\x1bP>|tmux 3.4\x1b\\",
        b"\x1bP0$r\x1b\\",
        b"\x1b_Gi=1;OK\x1b\\",
    ] {
        assert_eq!(Input::default().feed(bytes).key, None, "{bytes:?}");
    }
}

#[test]
fn a_long_osc_answer_split_in_three_is_one_answer() {
    let answer = format!("\x1b]11;rgb:{}\x1b\\", "1e1e/".repeat(300));
    let bytes = answer.as_bytes();
    let mut input = Input::default();
    let parts = [&bytes[..10], &bytes[10..900], &bytes[900..]];
    let seen: Vec<Seen> = parts.iter().map(|p| input.feed(p)).collect();
    assert!(seen.iter().all(|s| s.key.is_none()), "{seen:?}");
    assert_eq!(seen[2].sequences.len(), 1);
    assert_eq!(seen[2].sequences[0].shape, "ESC ] 11 …");
    assert_eq!(input.feed(b"a").key, Some(Kind::Text), "back in the ground");
}

#[test]
fn reports_and_keys_in_one_read() {
    let seen = Input::default().feed(b"\x1b[I\x1b[12;3Rx\x1b[O");
    assert_eq!(seen.key, Some(Kind::Text));
    assert_eq!(seen.sequences.len(), 3);
    let seen = Input::default().feed(b"\x1b[I\x1b[?1;2c\x1b]11;rgb:0/0/0\x07");
    assert_eq!(seen.key, None);
}

#[test]
fn a_paste_split_over_reads_is_a_paste_to_its_end() {
    let mut input = Input::default();
    assert_eq!(input.feed(b"\x1b[200~abc\x1b[2").key, Some(Kind::Paste));
    assert_eq!(input.feed(b"01~").key, Some(Kind::Paste));
    // After the end, a report is no key again.
    assert_eq!(input.feed(b"\x1b[I").key, None);
}

#[test]
fn a_paste_is_open_from_its_start_to_its_end_at_each_cut() {
    let bytes = b"\x1b[200~a\x1b[20\x1b[200~\r\x1b[201~";
    // A cut after `ESC [ 2` already holds (#587).
    const HOLD: usize = 3;
    let end = bytes.len();
    for cut in 0..=end {
        let mut input = Input::default();
        for (at, part) in [(cut, &bytes[..cut]), (end, &bytes[cut..])] {
            input.feed(part);
            assert_eq!(input.paste_open(), at >= HOLD && at < end, "{cut} {at}");
        }
    }
    let mut input = Input::default();
    for (at, b) in (1..).zip(bytes) {
        input.feed(&[*b]);
        assert_eq!(input.paste_open(), at >= HOLD && at < end, "{at}");
    }
    // The end of a paste with no start opens nothing.
    input.feed(b"\x1b[201~");
    assert!(!input.paste_open());
}

#[test]
fn a_start_mark_cut_after_its_digit_holds_like_an_open_paste() {
    // #587: a read that ends inside `ESC [ 2 0 0 ~`, after the `2`, can be the
    // start of a paste. The tool has the first part, so coor must wait.
    for cut in 3..6 {
        let mut input = Input::default();
        input.feed(&b"\x1b[200~"[..cut]);
        assert!(input.paste_open() && input.paste_mark(), "cut {cut}");
        input.feed(&b"\x1b[200~"[cut..]);
        assert!(input.paste_open() && !input.paste_mark(), "cut {cut}");
        input.feed(b"x\x1b[201~");
        assert!(!input.paste_open(), "cut {cut}");
    }
    // A different sequence after the cut clears the hold.
    let mut input = Input::default();
    input.feed(b"\x1b[2");
    assert!(input.paste_open());
    input.feed(b"~");
    assert!(!input.paste_open(), "the Insert key");
    // A lone Escape and Alt+[ are keys: they hold nothing.
    for key in [&b"\x1b"[..], b"\x1b["] {
        let mut input = Input::default();
        input.feed(key);
        assert!(!input.paste_open(), "{key:?}");
    }
}

#[test]
fn a_key_inside_a_broken_string_still_counts() {
    // An OSC with no end, then Enter of the user: the control byte ends it.
    let mut input = Input::default();
    assert_eq!(input.feed(b"\x1b]11;rgb:0").key, None);
    assert!(input.feed(b"\r").key.is_some_and(Kind::is_key));
    assert_eq!(input.feed(b"a").key, Some(Kind::Text));
    // A string that never ends stops at MAX_STRING bytes.
    let mut input = Input::default();
    let mut bytes = b"\x1bP".to_vec();
    bytes.extend(std::iter::repeat_n(b'x', super::MAX_STRING + 10));
    assert!(input.feed(&bytes).key.is_some());
}

#[test]
fn a_broken_csi_counts_and_reads_the_next_sequence() {
    let mut input = Input::default();
    let seen = input.feed(b"\x1b[12\x1b[I");
    assert_eq!(seen.key, Some(Kind::Broken));
    assert_eq!(seen.sequences.last().map(|s| s.kind), Some(Kind::Focus));
    let long = [b"\x1b[".as_slice(), &[b'1'; 100]].concat();
    assert!(Input::default().feed(&long).key.is_some());
}

#[test]
fn shapes_have_no_text_of_the_user() {
    let shapes = |bytes: &[u8]| -> Vec<String> {
        Input::default()
            .feed(bytes)
            .sequences
            .into_iter()
            .map(|s| s.shape)
            .collect()
    };
    assert_eq!(shapes(b"\x1b[I"), ["ESC [ I"]);
    assert_eq!(shapes(b"\x1b[12;3R"), ["ESC [ 12 … R"]);
    assert_eq!(shapes(b"\x1b[?2026;2$y"), ["ESC [ ? 2026 … $ y"]);
    assert_eq!(shapes(b"\x1b[48;24;80;480;960t"), ["ESC [ 48 … t"]);
    assert_eq!(shapes(b"\x1b[1;5C"), ["ESC [ … C"]);
    assert_eq!(shapes(b"\x1bP>|secret\x1b\\"), ["ESC P …"]);
    assert!(shapes(b"secret text").is_empty());
}

#[test]
fn the_trace_gate_lets_one_line_of_a_kind_in_a_second() {
    let mut gate = TraceGate::default();
    let t = Instant::now();
    assert!(gate.admit(Kind::Focus, t));
    assert!(!gate.admit(Kind::Focus, t + Duration::from_millis(500)));
    assert!(gate.admit(Kind::Mouse, t + Duration::from_millis(500)));
    assert!(gate.admit(Kind::Focus, t + Duration::from_millis(1000)));
}

#[test]
fn only_the_key_kinds_are_keys() {
    for (_, _, kind) in KEYS {
        assert!(kind.is_key());
    }
    for (_, _, kind) in REPORTS {
        assert!(!kind.is_key(), "{}", kind.name());
    }
}
