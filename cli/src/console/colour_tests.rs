//! Tests of the console colours (issue #299) with the Ratatui TestBackend.
use super::{colour, model::Model, view};
use crossterm::event::KeyCode;
use ratatui::{
    backend::TestBackend,
    buffer::{Buffer, Cell},
    style::{Color, Modifier, Style},
    widgets::Block,
    Terminal,
};
use serde_json::{json, Value};

const NOW: i64 = 1_798_848_000_000;
const ME: &str = "gh-1.console";

fn message(seq: u64, kind: &str, from: &str, to: &str, body: &str) -> Value {
    json!({"v":1,"seq":seq,"channel":"example/repo","kind":kind,"ts":"2027-01-01T23:55:00Z",
        "from":from,"to":to,"body":body,"nonce":format!("nonce-{seq:04}")})
}

fn fixture() -> Model {
    let mut lease = message(4, "lease", "one", "all", "lease change");
    lease["lease"] = json!({"op":"take","key":"issue:7","holder":"one","kind":"work",
        "lease_id":"lease-0001","expires_ms":NOW + 900_000});
    let mut command = message(5, "command", "boss", "one", "pause");
    command["command"] = json!({"cmd":"pause","args":{}});
    let mut model = Model::new("example/repo");
    model
        .snapshot(json!({
            "broker_time": NOW, "last_seq": 5,
            "agents": [
                {"agent_id":"alive","role":"worker","live_state":"live","streams":1,"unread":0},
                {"agent_id":"quiet","role":"worker","live_state":"idle","streams":1,"unread":0},
                {"agent_id":"away","role":"worker","live_state":"gone","streams":0,"unread":0}
            ],
            "queue": {"entries":[{"kind":"merge","pr":7,"state":"waiting"}]},
            "messages": [
                message(1, "msg", ME, "one", "REQ review #7"),
                message(2, "msg", "one", ME, "HOLD: main is red"),
                message(3, "msg", "two", "all", "plain news"),
                lease,
                command,
            ],
        }))
        .unwrap();
    model.me = ME.into();
    model.show_gone = true;
    model
}

fn render(model: &Model, palette: Option<Style>) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(200, 40)).unwrap();
    terminal
        .draw(|frame| {
            if let Some(palette) = palette {
                frame.render_widget(Block::default().style(palette), frame.area());
            }
            view::draw(frame, model);
        })
        .unwrap();
    terminal.backend().buffer().clone()
}

fn text(buffer: &Buffer) -> String {
    buffer.content.iter().map(Cell::symbol).collect()
}

/// The cell at the start of `needle` on the screen.
fn cell<'a>(buffer: &'a Buffer, needle: &str) -> &'a Cell {
    for row in buffer.content.chunks(usize::from(buffer.area.width)) {
        for start in 0..row.len() {
            let rest: String = row[start..].iter().map(Cell::symbol).collect();
            if rest.starts_with(needle) {
                return &row[start];
            }
        }
    }
    panic!("not on screen: {needle}\n{}", text(buffer));
}

fn palettes() -> [Style; 2] {
    [
        Style::default().fg(Color::White).bg(Color::Black),
        Style::default().fg(Color::Black).bg(Color::White),
    ]
}

#[test]
fn the_feed_marks_direction_with_a_sign_and_a_colour_on_dark_and_light() {
    let model = fixture();
    for palette in palettes() {
        let screen = render(&model, Some(palette));
        // Sent by this console, received, to all, and a broker notice.
        assert_eq!(cell(&screen, "→ 1 · ").fg, Color::Green);
        assert_eq!(cell(&screen, "< 2 · ").fg, Color::Cyan);
        assert_eq!(cell(&screen, "* 3 · ").fg, Color::Magenta);
        let notice = cell(&screen, "- 4 · ");
        assert_eq!(Some(notice.fg), palette.fg);
        assert!(notice.modifier.contains(Modifier::DIM));
        assert_eq!(cell(&screen, "< 5 · ").fg, Color::Cyan);
        let request = cell(&screen, "REQ review");
        assert_eq!(request.fg, Color::Cyan);
        assert!(request.modifier.contains(Modifier::BOLD));
        assert_eq!(cell(&screen, "HOLD: main").fg, Color::Red);
        assert_eq!(cell(&screen, "took issue:7").fg, Color::Green);
        assert_eq!(cell(&screen, "command: pause").fg, Color::Magenta);
        // A plain message keeps the colour of the terminal theme.
        assert_eq!(Some(cell(&screen, "plain news").fg), palette.fg);
    }
}

#[test]
fn the_recipient_all_stays_magenta_on_a_message_this_console_sent() {
    let mut model = fixture();
    let mut data = model.data.clone();
    data["last_seq"] = json!(6);
    data["messages"] = json!([message(6, "msg", ME, "all", "fleet news")]);
    model.snapshot(data).unwrap();
    let screen = render(&model, None);
    assert_eq!(cell(&screen, "→ 6 · ").fg, Color::Green);
    let to = cell(&screen, "all · fleet news");
    assert_eq!(to.fg, Color::Magenta);
    assert!(to.modifier.contains(Modifier::BOLD));
}

#[test]
fn without_the_own_agent_id_no_message_claims_to_be_sent_by_this_console() {
    let mut model = fixture();
    model.me.clear();
    let screen = render(&model, None);
    assert!(text(&screen).contains("< 1 · "));
    assert!(!text(&screen).contains("→ 1 · "));
}

#[test]
fn a_failed_identity_read_stays_visible_after_the_next_snapshot() {
    let mut model = fixture();
    model.me.clear();
    assert!(!text(&render(&model, None)).contains("own id unknown"));
    model.identify(Err(crate::error::CoorError::Transport("no route".into())));
    model.snapshot(model.data.clone()).unwrap();
    assert!(text(&render(&model, None)).contains("Enter detail | own id unknown"));
    model.identify(Ok(json!({"role":"console","agent":ME})));
    let screen = text(&render(&model, None));
    assert!(screen.contains("→ 1 · "), "{screen}");
    assert!(!screen.contains("own id unknown"), "{screen}");
}

#[test]
fn each_kind_of_message_has_its_style() {
    let bold = |colour| Style::default().fg(colour).add_modifier(Modifier::BOLD);
    let plain = |colour| Style::default().fg(colour);
    // Blue and yellow cases keep the theme foreground (docs/decisions/299-console-colour.md).
    let strong = Style::default().add_modifier(Modifier::BOLD);
    let faint = Style::default().add_modifier(Modifier::DIM);
    for (body, style) in [
        ("HOLD", bold(Color::Red)),
        ("STOP.", bold(Color::Red)),
        ("FREEZE worker-3: rebase", bold(Color::Red)),
        ("GO", bold(Color::Green)),
        ("ORDER: take #5", bold(Color::Magenta)),
        ("ASK: which account?", strong),
        ("REQ review #7", bold(Color::Cyan)),
        ("STATUS: building", strong),
        ("RESULT: DONE", strong),
        ("ACK UPDATE done: v1.0.0", strong),
        ("ACK UPDATE refused: remote update off", bold(Color::Red)),
        ("ERROR: build failed", bold(Color::Red)),
        ("DONE", strong),
        ("FYI: note", strong),
        ("ACK seen", strong),
        ("Please HOLD", Style::default()),
        ("GOOD news", Style::default()),
        ("hold on", Style::default()),
        ("", Style::default()),
    ] {
        let shown = colour::kind_style(&json!({"kind":"msg","body":body}));
        assert_eq!(shown, style, "{body}");
    }
    for (message, style) in [
        (
            json!({"kind":"lease","lease":{"op":"take"}}),
            plain(Color::Green),
        ),
        (json!({"kind":"lease","lease":{"op":"release"}}), strong),
        (json!({"kind":"lease","lease":{"op":"expire"}}), strong),
        (
            json!({"kind":"event","event":"queue_ready"}),
            plain(Color::Cyan),
        ),
        (
            json!({"kind":"event","event":"merge_refused"}),
            bold(Color::Red),
        ),
        (
            json!({"kind":"command","body":"pause"}),
            bold(Color::Magenta),
        ),
        (json!({"kind":"ack","body":"seen"}), strong),
    ] {
        assert_eq!(colour::kind_style(&message), style, "{message}");
    }
    // Broker notices and `gone` are dim, with no colour.
    assert_eq!(colour::Direction::Notice.style(), faint);
    assert_eq!(colour::state_style("gone"), faint);
    assert_eq!(colour::state_style("idle"), strong);
}

/// The state word of a compact Fleet entry: it follows the role.
fn state_cell<'a>(buffer: &'a Buffer, state: &str) -> &'a Cell {
    let needle = format!("(worker) | {state}");
    let width = usize::from(buffer.area.width);
    for (row, cells) in buffer.content.chunks(width).enumerate() {
        let symbols: Vec<&str> = cells.iter().map(Cell::symbol).collect();
        for start in 0..width {
            if symbols[start..].concat().starts_with(&needle) {
                return &buffer.content[row * width + start + needle.len() - state.len()];
            }
        }
    }
    panic!("no state {state}\n{}", text(buffer));
}

#[test]
fn the_fleet_colours_the_live_state_and_the_queue_line() {
    let mut model = fixture();
    let screen = render(&model, None);
    assert_eq!(state_cell(&screen, "live").fg, Color::Green);
    let idle = state_cell(&screen, "idle");
    assert_eq!(idle.fg, Color::Reset);
    assert!(idle.modifier.contains(Modifier::BOLD));
    let gone = state_cell(&screen, "gone");
    assert_eq!(gone.fg, Color::Reset);
    assert!(gone.modifier.contains(Modifier::DIM));
    model.key(KeyCode::Char('v')).unwrap();
    let screen = render(&model, None);
    assert_eq!(cell(&screen, "Queue merge PR 7").fg, Color::Cyan);
}

#[test]
fn a_refusal_or_failure_on_the_status_line_is_red() {
    let mut model = fixture();
    assert_ne!(cell(&render(&model, None), "Feed current").fg, Color::Red);
    model.can_send = false;
    model.key(KeyCode::Char('m')).unwrap();
    assert_eq!(cell(&render(&model, None), "Viewer access").fg, Color::Red);
    model.sent(Err(crate::error::CoorError::Transport("no route".into())));
    let screen = render(&model, None);
    assert_eq!(cell(&screen, "connection failed").fg, Color::Red);
}

#[test]
fn no_color_removes_each_colour_and_keeps_each_sign_and_word() {
    for keys in [
        vec![],
        vec![KeyCode::Char('v')],
        vec![KeyCode::Enter],
        vec![KeyCode::Char('?')],
    ] {
        let mut model = fixture();
        model.feed_warn("Feed unavailable: x. The view is stale.".into());
        for key in keys {
            model.key(key).unwrap();
        }
        let coloured = render(&model, None);
        model.colour = false;
        let plain = render(&model, None);
        assert_eq!(text(&plain), text(&coloured));
        assert!(plain
            .content
            .iter()
            .all(|cell| cell.fg == Color::Reset && cell.bg == Color::Reset));
    }
}

#[test]
fn no_color_and_a_dumb_terminal_turn_colour_off() {
    for (no_color, term, expected) in [
        (None, Some("xterm-256color"), true),
        (None, None, true),
        (Some(""), Some("xterm"), true),
        (Some("1"), Some("xterm"), false),
        (Some("0"), None, false),
        (None, Some("dumb"), false),
    ] {
        let env = |name: &str| match name {
            "NO_COLOR" => no_color.map(str::to_owned),
            "TERM" => term.map(str::to_owned),
            _ => None,
        };
        assert_eq!(colour::enabled(&env), expected, "{no_color:?} {term:?}");
    }
}

#[test]
fn the_own_agent_id_comes_from_a_valid_identity_answer_only() {
    let answer = json!({"role":"console","agent":ME});
    assert_eq!(colour::own_agent(&answer).as_deref(), Some(ME));
    for bad in [
        json!({}),
        json!({"agent":""}),
        json!({"agent":7}),
        json!({"agent":"a\u{1b}[2J"}),
    ] {
        assert_eq!(colour::own_agent(&bad), None, "{bad}");
    }
}
