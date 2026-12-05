//! More tests of the layouts (issue #310): small terminals, the narrow detail and the footer.
use super::{agents_shown, fixture, press, rows, screen};
use super::{Model, NOW};
use crate::console::{audit, cursor::Focus, model::Mode};
use crate::error::CoorError;
use crossterm::event::KeyCode;
use serde_json::json;

/// Each state that draws a different thing.
fn states() -> Vec<Model> {
    let changes: [fn(&mut Model); 9] = [
        |_| {},
        |model| model.cursor.focus = Focus::Fleet,
        |model| (model.cursor.focus, model.profile) = (Focus::Fleet, true),
        |model| model.expanded = true,
        |model| model.help = true,
        |model| (model.target, model.mode) = ("agent-01".into(), Mode::Compose),
        |model| model.mode = Mode::Target,
        |model| model.panel = audit::PANEL,
        |model| model.warn("a long reason ".repeat(40)),
    ];
    changes
        .into_iter()
        .map(|change| {
            let mut model = fixture();
            change(&mut model);
            model
        })
        .collect()
}

#[test]
fn no_size_stops_the_console() {
    for model in states() {
        for size in [
            (1, 1),
            (20, 5),
            (59, 15),
            (60, 16),
            (99, 16),
            (100, 16),
            (160, 16),
            (400, 16),
            (60, 200),
            (1, 200),
            (400, 1),
        ] {
            rows(&model, size.0, size.1);
        }
    }
}

#[test]
fn a_terminal_that_is_too_small_takes_no_key() {
    let mut model = fixture();
    model.target = "agent-01".into();
    model.body = "text".into();
    model.mode = Mode::Compose;
    rows(&model, 59, 15);
    assert!(model.key(KeyCode::Enter).unwrap().is_none(), "a blind send");
    assert!(model.mode == Mode::Compose);
    rows(&model, 80, 24);
    assert!(model.key(KeyCode::Enter).unwrap().is_some());
}

#[test]
fn a_long_narrow_detail_leaves_room_for_8_agents() {
    let mut model = fixture();
    let leases: Vec<_> = (0..40)
        .map(|n| {
            json!({"key":format!("issue:{}", 500 + n),"holder":"agent-01",
                "expires_ms":NOW + 900_000})
        })
        .collect();
    model.data["leases"] = json!(leases);
    press(&mut model, (80, 24), &[KeyCode::Tab]);
    for (width, height) in [(80, 24), (60, 16)] {
        let text = screen(&model, width, height);
        assert!(text.contains("more: Enter"), "{text}");
        assert!(agents_shown(&text) >= 8, "{height}: {text}");
    }
    // Enter shows the whole detail alone, and Esc returns to the list.
    press(&mut model, (80, 24), &[KeyCode::Enter]);
    let text = screen(&model, 80, 24);
    assert!(text.contains("Agent agent-01"), "{text}");
    assert_eq!(agents_shown(&text), 1, "{text}");
    press(&mut model, (80, 24), &[KeyCode::Esc]);
    assert!(screen(&model, 80, 24).contains("Fleet (12)"));
}

#[test]
fn a_view_key_or_tab_closes_the_agent_detail() {
    for key in [KeyCode::Tab, KeyCode::Char('1'), KeyCode::Char('v')] {
        let mut model = fixture();
        press(&mut model, (120, 40), &[KeyCode::Tab, KeyCode::Enter]);
        assert!(screen(&model, 120, 40).contains("Agent agent-01"));
        press(&mut model, (120, 40), &[key]);
        let text = screen(&model, 120, 40);
        assert!(!text.contains("Agent agent-01"), "{key:?}: {text}");
    }
}

#[test]
fn the_fleet_filter_shows_a_match_that_the_compact_entry_does_not_have() {
    let mut model = fixture();
    model.data["agents"][2]["owner"] = json!("octocat");
    for width in [80, 120] {
        model.fleet_filter = "octocat".into();
        model.cursor.focus = Focus::Fleet;
        let text = screen(&model, width, 30);
        assert!(text.contains("owner octocat"), "{text}");
        assert_eq!(agents_shown(&text), 1, "{text}");
    }
}

#[test]
fn a_filter_that_matches_many_lines_of_one_agent_keeps_the_entry_on_the_screen() {
    let mut model = fixture();
    let leases: Vec<_> = (0..40)
        .map(|n| {
            json!({"key":format!("file:needle-{n}"),"holder":"agent-01",
                "expires_ms":NOW + 900_000})
        })
        .collect();
    model.data["leases"] = json!(leases);
    model.fleet_filter = "needle".into();
    model.cursor.focus = Focus::Fleet;
    for (width, height) in [(60, 16), (120, 16)] {
        let text = screen(&model, width, height);
        assert!(text.contains("agent-01 (worker)"), "{text}");
        assert!(text.contains("file:needle-0"), "{text}");
    }
}

#[test]
fn a_long_reason_takes_more_footer_rows_and_is_not_cut() {
    let mut model = fixture();
    let reason = format!("{} END-OF-REASON", "no route to the broker; ".repeat(5));
    model.sent(Err(CoorError::Transport(reason)));
    model.mode = Mode::Browse;
    let text = rows(&model, 80, 24);
    let end = text.iter().position(|row| row.contains("END-OF-REASON"));
    assert!(end.is_some_and(|row| row >= 18), "{text:#?}");
    assert!(text[23].contains("? help"), "{text:#?}");
}

#[test]
fn the_footer_keeps_the_main_keys_at_100_and_160_columns() {
    let mut model = fixture();
    model.feed_current();
    let footer = |model: &Model, width| rows(model, width, 30).pop().unwrap();
    let wide = footer(&model, 160);
    for part in ["b broadcast", "r role", "d doing", "q quit"] {
        assert!(wide.contains(part), "{part}: {wide}");
    }
    model.panel = audit::PANEL;
    let audit = footer(&model, 100);
    for part in ["/ search", "q quit", "f operation"] {
        assert!(audit.contains(part), "{part}: {audit}");
    }
}
