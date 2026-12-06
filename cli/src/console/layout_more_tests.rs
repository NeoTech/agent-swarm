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

const ADVICE: &str = "A new send retries the same message and key.";
const SIZES: [(u16, u16); 6] = [
    (60, 16),
    (80, 24),
    (99, 20),
    (100, 20),
    (159, 20),
    (160, 20),
];

/// A cause that fills the 300 characters of one error line.
fn longest_cause() -> String {
    let end = " END-OF-REASON";
    let room = 300 - "connection failed: ".len() - end.len();
    let cause = "no route to the broker; ".repeat(20);
    format!("{}{end}", &cause[..room])
}

/// The rows under the panes as one text.
fn footer_text(model: &Model, width: u16, height: u16) -> String {
    let text = rows(model, width, height);
    let end = text.iter().rposition(|row| row.starts_with(['└', '┗']));
    let words: Vec<&str> = text[end.map_or(0, |row| row + 1)..]
        .iter()
        .flat_map(|row| row.split_whitespace())
        .collect();
    words.join(" ")
}

#[test]
fn a_reason_of_the_maximum_length_is_whole_at_each_width() {
    let mut model = fixture();
    model.feed_current();
    model.sent(Err(CoorError::Transport(longest_cause())));
    model.mode = Mode::Browse;
    for (width, height) in SIZES {
        let footer = footer_text(&model, width, height);
        assert!(footer.starts_with("Feed current. | connection"), "{footer}");
        assert!(footer.contains("END-OF-REASON."), "{width}: {footer}");
        assert!(footer.contains(ADVICE), "{width}: {footer}");
        assert!(!footer.contains('…'), "{width}: {footer}");
        assert!(footer.ends_with("? help"), "{width}: {footer}");
    }
}

#[test]
fn a_status_that_cannot_fit_marks_the_cut_and_keeps_the_retry_advice() {
    let mut model = fixture();
    model.feed_warn(format!("Feed unavailable: {}.", longest_cause()));
    model.health_read(Err(CoorError::Transport(longest_cause())));
    model.sent(Err(CoorError::Transport(longest_cause())));
    model.mode = Mode::Browse;
    for (width, height) in SIZES {
        let footer = footer_text(&model, width, height);
        assert!(footer.contains(ADVICE), "{width}: {footer}");
        assert!(footer.ends_with("? help"), "{width}: {footer}");
        if width < 159 {
            assert!(footer.contains('…'), "{width}: {footer}");
        }
    }
}

#[test]
fn the_send_box_keeps_its_keys_under_a_long_reason() {
    let mut model = fixture();
    model.target = "agent-01".into();
    model.mode = Mode::Compose;
    model.sent(Err(CoorError::Transport(longest_cause())));
    for (width, height) in SIZES {
        let text = screen(&model, width, height);
        let boxed = text.find("Send─").and_then(|at| text.get(at..));
        let boxed = boxed.unwrap_or_default();
        assert!(boxed.contains("To: "), "{width}: {text}");
        assert!(boxed.contains("Enter send"), "{width}: {text}");
        assert!(boxed.contains("and key."), "{width}: {text}");
    }
}

/// A model with each filter of the header on.
fn filtered() -> Model {
    let mut model = fixture();
    model.channel = "NeoTech/Camcraft-long-channel".into();
    model.health = json!({"version":"0.1.6","commit":"0123456789ab"});
    model.role = 1;
    model.doing.filter = 1;
    model.filter_agent = true;
    model.agent_filter = "agent-01".into();
    model.kind = 1;
    model.search = "needle".into();
    model
}

#[test]
fn a_narrow_header_counts_the_filters_that_it_does_not_show() {
    let mut model = filtered();
    let header = rows(&model, 60, 16)[0].trim_end().to_owned();
    assert!(!header.contains("0123456789ab"), "{header}");
    let shown = ["role ", "doing ", "agent ", "kind ", "search: "];
    let shown = shown.iter().filter(|name| header.contains(*name)).count();
    assert!(
        header.ends_with(&format!("+{} filters", 5 - shown)),
        "{header}"
    );
    // A wide line has the commit and each filter.
    let header = rows(&model, 180, 50)[0].clone();
    assert!(header.contains("0123456789ab"), "{header}");
    assert!(header.contains("search: needle"), "{header}");
    // A typed search that is too long keeps its end and the cursor.
    model.search = format!("{}tail", "x".repeat(80));
    model.mode = Mode::Search;
    let header = rows(&model, 60, 16)[0].trim_end().to_owned();
    assert!(header.contains('…'), "{header}");
    assert!(header.contains("tail_"), "{header}");
    assert!(header.ends_with("+4 filters"), "{header}");
}

#[test]
fn the_more_line_names_the_keys_that_show_the_detail() {
    let mut model = fixture();
    model.cursor.focus = Focus::Fleet;
    let leases: Vec<_> = (0..40)
        .map(|n| {
            json!({"key":format!("issue:{}", 500 + n),"holder":"agent-01",
                "expires_ms":NOW + 900_000})
        })
        .collect();
    model.data["leases"] = json!(leases);
    let text = screen(&model, 80, 24);
    assert!(text.contains("more: Enter agent "), "{text}");
    model.mode = Mode::Filter;
    let text = screen(&model, 80, 24);
    assert!(text.contains("more: Enter keep, Enter agent"), "{text}");
}

#[test]
fn a_wide_terminal_shows_the_opened_agent_once() {
    let mut model = fixture();
    press(&mut model, (180, 50), &[KeyCode::Tab, KeyCode::Enter]);
    let text = screen(&model, 180, 50);
    assert!(text.contains("Agent agent-01"), "{text}");
    assert!(!text.contains("Detail: agent"), "{text}");
    assert_eq!(text.matches("min ago").count(), 1, "{text}");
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
