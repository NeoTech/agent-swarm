//! Tests of the screen model of `coor wrap` (model.rs, NeoTech/agent-swarm#446): a resize, a small screen and a failure of the parser (ECMA-48 input).
use super::*;

/// 40 wide characters: 80 columns.
fn wide_row() -> String {
    "漢".repeat(40)
}

fn claude() -> Profile {
    Profile::built_in("claude").unwrap()
}

fn idle_screen() -> String {
    let frame = "─".repeat(30);
    format!("\x1b[2J\x1b[H{frame}\r\n❯\u{a0}\r\n{frame}")
}

#[test]
fn a_resize_that_cuts_a_wide_character_does_not_end_the_model() {
    let mut model = Model::new((80, 24));
    model.process(wide_row().as_bytes());
    model.resize((61, 24), Some(&claude()));
    model.process(b"\x1b[1;1H\x1b[K");
    assert!(!model.take_failure());
    // The tool draws again: the field is found at the new size.
    model.process(idle_screen().as_bytes());
    assert_eq!(model.field(&claude()), Field::Empty);
}

#[test]
fn a_resize_with_no_new_drawing_keeps_the_field_and_the_cursor() {
    let frame = "─".repeat(30);
    let draw =
        |text: &str| format!("\x1b[2J\x1b[H漢\r\n{frame}\r\n❯\u{a0}{text}\r\n{frame}\x1b[3;3H");
    for (text, field) in [
        ("", Field::Empty),
        ("\x1b[2mTry \"this\"\x1b[m", Field::Empty),
        ("my text", Field::Text),
    ] {
        for size in [(80, 40), (120, 24), (61, 24), (40, 10)] {
            let mut model = Model::new((80, 24));
            model.process(draw(text).as_bytes());
            model.resize(size, Some(&claude()));
            assert!(!model.take_failure());
            assert_eq!(model.field(&claude()), field, "{text:?} {size:?}");
            // The next output goes to the place of the cursor: the field.
            model.process(b"x");
            assert_eq!(model.field(&claude()), Field::Text, "{text:?} {size:?}");
        }
    }
}

#[test]
fn the_paste_mode_follows_the_tool_and_stays_after_a_resize() {
    let mut model = Model::new((80, 24));
    assert!(!model.bracketed_paste(), "off at the start");
    // The sequence can come in two reads.
    model.process(b"\x1b[?20");
    model.process(b"04h");
    assert!(model.bracketed_paste());
    model.resize((61, 30), Some(&claude()));
    assert!(model.bracketed_paste(), "a resize keeps the mode");
    model.process(b"\x1b[?2004l");
    assert!(!model.bracketed_paste());
    model.resize((80, 24), Some(&claude()));
    assert!(!model.bracketed_paste());
    // A window that is too small for the screen model does not lose the mode.
    model.resize((5, 1), Some(&claude()));
    model.process(b"\x1b[?2004h");
    model.resize((80, 24), Some(&claude()));
    assert!(model.bracketed_paste());
}

#[test]
fn a_resize_in_the_middle_of_a_mode_change_does_not_lose_the_change() {
    let (on, off) = (&b"\x1b[?2004h"[..], &b"\x1b[?2004l"[..]);
    for (first, second, want) in [(on, off, false), (off, on, true)] {
        for cut in 0..=second.len() {
            for sizes in [&[(81, 24)][..], &[(61, 30), (80, 24)], &[(5, 1), (80, 24)]] {
                let mut model = Model::new((80, 24));
                model.process(first);
                model.process(&second[..cut]);
                for size in sizes {
                    model.resize(*size, Some(&claude()));
                }
                model.process(&second[cut..]);
                model.process(idle_screen().as_bytes());
                assert_eq!(model.bracketed_paste(), want, "cut {cut} {sizes:?}");
                assert_eq!(model.field(&claude()), Field::Empty, "cut {cut} {sizes:?}");
                assert!(!model.take_failure());
            }
        }
    }
}

#[test]
fn the_clear_of_a_resize_that_cuts_a_dialog_keeps_a_cut_mode_change() {
    // #587: the clear that coor makes goes only to the screen parser.
    let profile = Profile {
        dialog: vec!["Allow this edit?".into()],
        ..claude()
    };
    let below = format!("{}\x1b[20;1HAllow this edit?", idle_screen());
    let (on, off) = (&b"\x1b[?2004h"[..], &b"\x1b[?2004l"[..]);
    for (first, second, want) in [(on, off, false), (off, on, true)] {
        for cut in 0..=second.len() {
            let mut model = Model::new((80, 24));
            model.process(first);
            model.process(below.as_bytes());
            model.process(&second[..cut]);
            model.resize((80, 10), Some(&profile));
            assert_eq!(model.field(&profile), Field::Absent, "cut {cut}");
            model.process(&second[cut..]);
            model.process(idle_screen().as_bytes());
            assert_eq!(model.bracketed_paste(), want, "cut {cut}");
            assert_eq!(model.field(&profile), Field::Empty, "cut {cut}");
        }
    }
}

#[test]
fn text_that_a_smaller_window_cuts_keeps_the_field_blocked() {
    let frame = "─".repeat(30);
    for text in ["draft", "漢"] {
        // The text starts at column 40 (from 0): 40 columns cut all of it,
        // 41 columns cut the wide character in two.
        let draw = format!("{frame}\r\n❯\u{a0}{}{text}\r\n{frame}", " ".repeat(38));
        for sizes in [
            &[(40, 24)][..],
            &[(41, 24)],
            &[(40, 24), (20, 24)],
            &[(40, 24), (80, 24)],
        ] {
            let mut model = Model::new((80, 24));
            model.process(draw.as_bytes());
            for size in sizes {
                model.resize(*size, Some(&claude()));
                assert_eq!(model.field(&claude()), Field::Text, "{text} {sizes:?}");
            }
            // Output in a different place is no proof.
            model.process(b"\x1b[10;1Hworking");
            assert_eq!(model.field(&claude()), Field::Text, "{text} {sizes:?}");
            // A new drawing of the input row is.
            model.process("\x1b[2;1H\x1b[K❯\u{a0}".as_bytes());
            assert_eq!(model.field(&claude()), Field::Empty, "{text} {sizes:?}");
        }
    }
}

#[test]
fn a_dialog_that_a_smaller_window_cuts_keeps_the_field_blocked() {
    let profile = Profile {
        dialog: vec!["Allow this edit?".into()],
        ..claude()
    };
    let right = format!("{}\x1b[6;50HAllow this edit?", idle_screen());
    let below = format!("{}\x1b[20;1HAllow this edit?", idle_screen());
    for (draw, size) in [(right, (55, 24)), (below, (80, 10))] {
        let mut model = Model::new((80, 24));
        model.process(draw.as_bytes());
        model.resize(size, Some(&profile));
        assert_eq!(model.field(&profile), Field::Absent, "{size:?}");
        model.process(idle_screen().as_bytes());
        assert_eq!(model.field(&profile), Field::Empty, "{size:?}");
    }
}

#[test]
fn output_and_resizes_in_any_order_do_not_end_the_model() {
    // A small generator with a fixed seed (xorshift), so a failure repeats.
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |max: u16| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        u16::try_from(seed % u64::from(max)).unwrap()
    };
    for run in 0..300 {
        let mut model = Model::new((80, 24));
        for _ in 0..60 {
            let (a, b) = (next(130) + 1, next(45) + 1);
            let out = match next(12) {
                0 => {
                    model.resize((a, b), Some(&claude()));
                    continue;
                }
                1..=4 => "漢a".repeat(usize::from(a)),
                5 => format!("\x1b[{b};{a}H"),
                6 => "\x1b[K".into(),
                7 => format!("\x1b[{a}X"),
                8 => format!("\x1b[{a}P"),
                9 => format!("\x1b[{a}@"),
                10 => "\x1b[?1049h".into(),
                _ => "\x1b[?1049l\r\n".into(),
            };
            model.process(out.as_bytes());
            assert!(!model.take_failure(), "run {run}: {out:?}");
        }
    }
}

#[test]
fn a_panic_of_the_parser_ends_the_model_only_until_the_next_resize() {
    // The fault of vt100 0.16: `set_size` cuts a wide character.
    let mut parser = vt100::Parser::new(24, 80, 0);
    parser.process(wide_row().as_bytes());
    parser.screen_mut().set_size(24, 61);
    let mut model = Model {
        parser: Some(parser),
        modes: modes_parser(),
        failed: false,
    };
    model.process(b"\x1b[?2004h\x1b[1;61H\x1b[K");
    assert!(model.take_failure(), "the input must reach the fault");
    assert!(model.bracketed_paste(), "the failure keeps the mode");
    assert!(!model.take_failure(), "one log line for each failure");
    model.process(idle_screen().as_bytes());
    assert_eq!(model.field(&claude()), Field::Absent);
    model.resize((80, 24), Some(&claude()));
    model.process(idle_screen().as_bytes());
    assert_eq!(model.field(&claude()), Field::Empty);
}

#[test]
fn a_very_small_screen_takes_wide_characters() {
    for size in [(0, 0), (1, 1), (1, 24), (80, 1), (9, 24), (10, 2)] {
        let mut model = Model::new(size);
        model.process(format!("{}\x1b[K\r\n漢", wide_row()).as_bytes());
        assert!(!model.take_failure(), "{size:?}");
        assert_eq!(model.field(&claude()), Field::Absent, "{size:?}");
    }
}

#[test]
fn a_size_of_zero_is_not_usable() {
    assert_eq!(usable(Some((0, 0))), None);
    assert_eq!(usable(Some((80, 0))), None);
    assert_eq!(usable(None), None);
    assert_eq!(usable(Some((1, 1))), Some((1, 1)));
}
