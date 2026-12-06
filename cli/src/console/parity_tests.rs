//! TUI parity regression tests using Ratatui TestBackend; broker fields from docs/console.md.
use super::{
    model::{Mode, Model, ROLES},
    view,
};
use crossterm::event::KeyCode;
use ratatui::{
    backend::TestBackend,
    buffer::Buffer,
    style::{Color, Style},
    widgets::Block,
    Terminal,
};
use serde_json::json;
use std::path::PathBuf;

const NOW: i64 = 1_798_848_000_000;

fn fixture() -> Model {
    let mut model = Model::new("example/repo");
    model.snapshot(json!({
        "broker_time": NOW,
        "broker": {"version":"0.0.0", "commit":"abcdef0", "deployed_at":null},
        "agents": [
            {"agent_id":"one", "role":"worker", "last_seen":"2027-01-01T23:55:00Z", "streams":1, "unread":2},
            {"agent_id":"two", "role":"coordinator", "last_seen":"2027-01-01T23:50:00Z", "streams":0, "unread":0},
            {"agent_id":"service", "role":"reader", "last_seen":"2027-01-01T23:55:00Z", "streams":1, "unread":0}
        ],
        "aliases":[{"agent_id":"one", "name":"Pilot"}],
        "leases":[
            {"key":"issue:5075", "holder":"one", "kind":"work", "taken_ms": NOW-7_200_000, "expires_ms":NOW+900_000, "modules":"cli"},
            {"key":"issue:5076", "holder":"one", "kind":"work", "taken_ms": NOW-14_400_000, "expires_ms":NOW+900_000, "modules":"worker"}
        ],
        "last_seq":2,
        "messages":[
            {"v":1,"seq":1,"channel":"example/repo","kind":"msg","ts":"2027-01-01T23:55:00Z","from":"one","to":"two","body":"hello fleet"},
            {"v":1,"seq":2,"channel":"example/repo","kind":"lease","ts":"2027-01-01T23:56:00Z","from":"one","to":"all","body":"lease change","lease":{"op":"take","key":"issue:5075","holder":"one"}}
        ],
        "activity":[], "queue":{"entries":[]},
        "metrics":{"gauges":{"open_streams":2,"connected_agents":2},"counters":{"messages.accepted":{"hour":2}}}
    })).unwrap();
    model
}

fn screen(model: &Model, width: u16, light: bool) -> (String, Buffer) {
    sized(model, (width, 40), light)
}

fn sized(model: &Model, (width, height): (u16, u16), light: bool) -> (String, Buffer) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    let palette = if light {
        Style::default().fg(Color::Black).bg(Color::White)
    } else {
        Style::default().fg(Color::White).bg(Color::Black)
    };
    terminal
        .draw(|frame| {
            frame.render_widget(Block::default().style(palette), frame.area());
            view::draw(frame, model);
        })
        .unwrap();
    let buffer = terminal.backend().buffer().clone();
    let text = buffer
        .content
        .chunks(usize::from(width))
        .map(|row| {
            row.iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n");
    (text, buffer)
}

fn home() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "coor-console-{}-{}",
        std::process::id(),
        crate::message::new_nonce().unwrap()
    ));
    std::fs::create_dir(&path).unwrap();
    path
}

#[test]
fn fleet_renders_aliases_roles_and_lease_age_colours_in_each_terminal() {
    let mut model = fixture();
    model.data["leases"][0]["taken_ms"] = json!(NOW - 10_800_000);
    model.data["leases"][1]["taken_ms"] = json!(NOW - 18_000_000);
    // Issue #310: the leases of an agent are in its detail.
    model.cursor.focus = super::cursor::Focus::Fleet;
    model.profile = true;
    for width in [100, 160] {
        for light in [false, true] {
            let (text, buffer) = screen(&model, width, light);
            assert!(text.contains("Pilot"), "{text}");
            assert!(text.contains("worker"), "{text}");
            assert!(text.contains("min ago"), "{text}");
            assert!(text.contains("issue:5075"), "{text}");
            assert!(text.contains("issue:5076"), "{text}");
            assert!(!text.contains("service (reader)"), "{text}");
            assert!(buffer.content.iter().any(|cell| cell.fg == Color::Yellow));
            assert!(buffer.content.iter().any(|cell| cell.fg == Color::Red));
        }
    }
}

#[test]
fn message_rows_are_compact_and_enter_shows_pretty_json() {
    let mut model = fixture();
    for width in [100, 160] {
        for light in [false, true] {
            let (text, _) = screen(&model, width, light);
            assert_eq!(
                text.lines()
                    .filter(|line| line.contains("hello fleet"))
                    .count(),
                1
            );
            assert!(text.contains("took issue:5075"), "{text}");
        }
    }
    model.key(KeyCode::Enter).unwrap();
    assert!(model.expanded);
    // Issue #312: the detail is text first; `x` gives the JSON.
    model.key(KeyCode::Char('x')).unwrap();
    for width in [100, 160] {
        for light in [false, true] {
            let (text, buffer) = screen(&model, width, light);
            assert!(text.contains("\"seq\": 2"), "{text}");
            assert!(text.contains("\"kind\": \"lease\""), "{text}");
            assert!(buffer
                .content
                .iter()
                .any(|cell| matches!(cell.fg, Color::Cyan | Color::Green)));
        }
    }
}

#[test]
fn aliases_leases_and_roles_filter_the_fleet_and_clear_resets_filters() {
    let mut model = fixture();
    model.fleet_filter = "pilot".into();
    assert_eq!(model.agents().len(), 1);
    assert_eq!(model.agent(), "one");
    assert!(!model.visible().is_empty());
    model.fleet_filter = "issue:5075".into();
    assert_eq!(model.agents().len(), 1);
    assert_eq!(model.agent(), "one");
    model.fleet_filter.clear();
    model.role = ROLES.iter().position(|role| *role == "reader").unwrap();
    assert_eq!(model.agents().len(), 1);
    assert_eq!(model.agent(), "service");
    model.key(KeyCode::Char('c')).unwrap();
    assert_eq!(model.role, 0);
    assert!(model.search.is_empty() && model.fleet_filter.is_empty());
    assert!(!model.filter_agent);
    assert_eq!(model.agents().len(), 2);
}

#[test]
fn filters_round_trip_in_an_isolated_home_without_drafts_or_messages() {
    let home = home();
    let mut model = fixture();
    model.search = "hello".into();
    model.fleet_filter = "Pilot".into();
    model.role = 1;
    model.kind = 2;
    model.show_services = true;
    model.key(KeyCode::Char(' ')).unwrap();
    model.body = "a private draft".into();
    model.save_filters(&home).unwrap();
    let text = std::fs::read_to_string(home.join("console.toml")).unwrap();
    assert!(!text.contains("private draft"));
    assert!(!text.contains("hello fleet"));
    let mut restored = fixture();
    restored.restore_filters(&home).unwrap();
    assert_eq!(restored.search, model.search);
    assert_eq!(restored.fleet_filter, model.fleet_filter);
    assert_eq!(restored.role, model.role);
    assert_eq!(restored.kind, model.kind);
    assert_eq!(restored.show_services, model.show_services);
    assert_eq!(restored.filter_agent, model.filter_agent);
    assert_eq!(restored.agent(), "one");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn picker_labels_resolve_to_agent_ids_and_viewers_cannot_send() {
    let mut model = fixture();
    let targets = model.targets();
    assert!(targets
        .iter()
        .any(|(id, label)| id == "all" && label.contains("all")));
    assert!(targets
        .iter()
        .any(|(id, label)| id == "one" && label.contains("Pilot")));
    model.can_send = false;
    model.key(KeyCode::Char('m')).unwrap();
    assert!(model.mode == Mode::Browse);
    model.mode = Mode::Compose;
    model.target = "one".into();
    model.body = "hello".into();
    assert!(model.key(KeyCode::Enter).unwrap().is_none());
}

#[test]
fn templates_require_filled_placeholders_and_sent_confirmation_is_inline() {
    let mut model = fixture();
    model.key(KeyCode::Char('m')).unwrap();
    model.key(KeyCode::F(2)).unwrap();
    assert!(model.body.contains('<'));
    model.target = "one".into();
    model.mode = Mode::Compose;
    assert!(model.key(KeyCode::Enter).unwrap().is_none());
    model.body = "FYI: maintenance on host at 18:00; jobs there may stop.".into();
    assert!(model.key(KeyCode::Enter).unwrap().is_some());
    model.sent(Ok(()));
    for width in [100, 160] {
        for light in [false, true] {
            let (text, _) = screen(&model, width, light);
            assert!(text.to_lowercase().contains("sent"), "{text}");
        }
    }
}

#[test]
fn help_and_newer_broker_guidance_render_in_each_terminal() {
    let mut model = fixture();
    model.health = json!({"version":"999.0.0","commit":"feed123"});
    for width in [100, 160] {
        for light in [false, true] {
            let (text, _) = screen(&model, width, light);
            assert!(text.contains("999.0.0"), "{text}");
            assert!(text.contains("feed123"), "{text}");
            assert!(text.contains("coor self-update"), "{text}");
        }
    }
    model.key(KeyCode::Char('?')).unwrap();
    assert!(model.help);
    for width in [100, 160] {
        for light in [false, true] {
            let (text, _) = screen(&model, width, light);
            assert!(text.contains("Search") || text.contains("search"), "{text}");
        }
    }
    // Issue #311: the role help is below the keys; scroll to it.
    for _ in 0..5 {
        model.key(KeyCode::PageDown).unwrap();
        screen(&model, 100, false);
    }
    for width in [100, 160] {
        for light in [false, true] {
            let (text, _) = screen(&model, width, light);
            assert!(text.contains("worker: Send messages"), "{text}");
            assert!(text.contains("reader: Read messages"), "{text}");
        }
    }
}

#[test]
fn parity_parts_have_screen_snapshots_at_each_size_and_palette() {
    for part in [
        "fleet", "messages", "filters", "send", "help", "version", "audit",
    ] {
        let mut model = fixture();
        model.help = false;
        model.expanded = false;
        model.search.clear();
        model.fleet_filter.clear();
        model.mode = Mode::Browse;
        model.feed_current();
        model.health = json!({"version":"0.0.0","commit":"abcdef0"});
        match part {
            // A narrow terminal shows the fleet only while the fleet has the focus.
            "fleet" => model.cursor.focus = super::cursor::Focus::Fleet,
            "messages" => model.expanded = true,
            "filters" => model.fleet_filter = "Pilot".into(),
            "send" => {
                model.target = "one".into();
                model.body = "Maintenance at 18:00.".into();
                model.mode = Mode::Target;
            }
            "help" => model.help = true,
            "version" => model.health = json!({"version":"999.0.0","commit":"feed123"}),
            "audit" => {
                model.panel = super::audit::PANEL;
                model.audit.loaded(Ok(vec![super::audit::Row {
                    when: "2027-01-01T23:55:00Z".into(),
                    what: "token_revoke".into(),
                    who: "two".into(),
                    target: "token 0123456789abcdef: 1 revoked".into(),
                    why: "rotation".into(),
                }]
                .into()));
            }
            _ => {}
        }
        for (width, height) in [(80, 24), (120, 40), (180, 50)] {
            for light in [false, true] {
                let (mut text, _) = sized(&model, (width, height), light);
                for stamp in [
                    "2027-01-01T23:55:00Z",
                    "2027-01-01T23:56:00Z",
                    "2027-01-01T23:50:00Z",
                ] {
                    text = text.replace(&super::extras::local_time(stamp), "<local time>");
                    text = text.replace(
                        &format!(" · {} · ", super::extras::short_time(stamp)),
                        " · <local> · ",
                    );
                }
                let palette = if light { "light" } else { "dark" };
                let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("src/console/snapshots")
                    .join(format!("{part}-{width}x{height}-{palette}.txt"));
                if std::env::var_os("UPDATE_CONSOLE_SNAPSHOTS").is_some() {
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    std::fs::write(&path, format!("{text}\n")).unwrap();
                }
                assert_eq!(
                    // A Windows checkout can give CRLF line ends; compare the text only.
                    std::fs::read_to_string(&path)
                        .unwrap()
                        .replace("\r\n", "\n"),
                    format!("{text}\n"),
                    "{}",
                    path.display()
                );
            }
        }
    }
}

#[path = "parity_extra_tests.rs"]
mod extra;
