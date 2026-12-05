//! Tests of the key table (issue #311): the handlers act only on listed keys, and no key has two actions.
use super::{
    audit,
    cursor::Focus,
    help, keys,
    model::{Mode, Model},
    quit::{self, Flow},
    view,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, Terminal};
use serde_json::json;

/// Each state with its own set of live keys.
const STATES: [&str; 19] = [
    "messages",
    // The focus is on the Fleet pane.
    "fleet",
    "leases",
    "audit",
    "detail",
    "help",
    "search",
    "filter",
    "to",
    "body",
    "confirm",
    "quit",
    "sending",
    "sent",
    // A send with no confirmed result waits for its retry.
    "retry",
    "retry-to",
    "retry-body",
    // The text to copy by hand is on the screen.
    "copy",
    // A person message waits for the bell.
    "unread",
];

/// A key of the footer that has nothing to do in this state: no detail or help to close,
/// or the view that is already open.
const END_STOPS: [(&str, KeyCode); 13] = [
    ("leases", KeyCode::Char('2')),
    ("audit", KeyCode::Char('5')),
    ("messages", KeyCode::Char('1')),
    ("fleet", KeyCode::Char('1')),
    ("detail", KeyCode::Char('1')),
    ("retry", KeyCode::Char('1')),
    ("messages", KeyCode::Esc),
    ("fleet", KeyCode::Esc),
    ("leases", KeyCode::Esc),
    ("audit", KeyCode::Esc),
    ("retry", KeyCode::Esc),
    ("unread", KeyCode::Char('2')),
    ("unread", KeyCode::Esc),
];

fn state(name: &str) -> Model {
    let agents = ["one", "two", "three"].map(|id| json!({"agent_id":id,"role":"worker"}));
    let messages = [1, 2, 3].map(|seq| {
        json!({"v":1,"seq":seq,"channel":"example/repo",
            "kind":"msg","ts":"time","from":"one","to":"all","body":"hello"})
    });
    let leases = [1, 2, 3].map(
        |n| json!({"key":format!("issue:{n}"),"holder":"one","expires_ms":1_798_848_900_000_i64}),
    );
    let mut model = Model::new("example/repo");
    model
        .snapshot(json!({
            "broker_time": 1_798_848_000_000_i64, "last_seq": 3,
            // Three of each, so that each cursor starts between the two ends.
            "agents": agents, "messages": messages, "leases": leases,
        }))
        .unwrap();
    // A draft, so that `q` and each edit key have something to act on.
    model.target = "one".into();
    model.body = "text".into();
    model.search = "o".into();
    model.selected = 1;
    model.move_cursor(KeyCode::Up);
    model.cursor.line = Some((1, String::new()));
    let row = |what: &str| audit::Row {
        when: String::new(),
        what: what.into(),
        who: "one".into(),
        target: String::new(),
        why: String::new(),
    };
    model
        .audit
        .loaded(Ok(vec![row("one"), row("two"), row("three")].into()));
    match name {
        "fleet" => model.cursor.focus = Focus::Fleet,
        "leases" => model.panel = 1,
        "audit" => model.panel = audit::PANEL,
        "detail" => model.expanded = true,
        "help" => model.help = true,
        "search" => model.mode = Mode::Search,
        // The text matches each agent, so the selection stays.
        "filter" => (model.fleet_filter, model.mode) = ("o".into(), Mode::Filter),
        "to" => model.mode = Mode::Target,
        "body" => model.mode = Mode::Compose,
        "confirm" => model.mode = Mode::Confirm,
        "quit" => model.mode = Mode::Quit,
        "sending" => model.mode = Mode::Sending,
        "sent" => {
            model.body.clear();
            model.mode = Mode::Sent(std::time::Instant::now());
        }
        "retry" => model.nonce = Some("nonce".into()),
        "retry-to" => (model.nonce, model.mode) = (Some("nonce".into()), Mode::Target),
        "retry-body" => (model.nonce, model.mode) = (Some("nonce".into()), Mode::Compose),
        // Longer than the screen, so that it scrolls.
        "copy" => model.copy_text = Some((0..80).map(|n| format!("{n}\n")).collect()),
        "unread" => {
            model.panel = 1;
            model.messages[0]["notify"] = json!(true);
        }
        _ => {}
    }
    model
}

fn every_key() -> Vec<KeyCode> {
    use KeyCode::*;
    let mut codes = vec![
        Enter, Esc, Backspace, Tab, BackTab, Up, Down, Left, Right, Home, End, PageUp, PageDown,
        Insert, Delete,
    ];
    codes.extend((1..=12).map(F));
    codes.extend((' '..='~').map(Char));
    codes.push(Char('λ'));
    codes
}

/// All that a key can change, on the screen and behind it.
fn fingerprint(model: &Model) -> String {
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    terminal.draw(|frame| view::draw(frame, model)).unwrap();
    let screen: String = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .map(|cell| cell.symbol())
        .collect();
    format!(
        "{screen}{:?}",
        (
            (
                model.selected,
                model.panel,
                (model.cursor.focus, model.cursor.message, &model.cursor.line),
                model.kind,
                model.role
            ),
            (
                model.help,
                model.help_scroll.top,
                model.expanded,
                model.filter_agent
            ),
            (model.show_services, model.show_retired, model.show_gone),
            (
                model.doing.filter,
                model.audit.op,
                model.audit.since,
                model.template
            ),
            (
                &model.search,
                &model.fleet_filter,
                &model.target,
                &model.body,
                &model.agent_filter
            ),
        )
    )
}

fn press(model: &mut Model, code: KeyCode) -> Flow {
    let key = KeyEvent::new(code, KeyModifiers::NONE);
    quit::on_key(model, key, &|_| Ok(None)).unwrap()
}

#[test]
fn a_handler_acts_only_on_a_key_of_the_table() {
    for name in STATES {
        for code in every_key() {
            let mut model = state(name);
            if keys::action(&model, code).is_some() {
                continue;
            }
            // A character is text in a field, and each other key cancels a broadcast.
            let text = matches!(
                name,
                "search" | "filter" | "to" | "body" | "retry-to" | "retry-body"
            ) && matches!(code, KeyCode::Char(_));
            if text || name == "confirm" {
                continue;
            }
            let before = fingerprint(&model);
            let flow = press(&mut model, code);
            assert!(
                matches!(flow, Flow::Continue(None)) && fingerprint(&model) == before,
                "{name}: {code:?} acts and is not in the table"
            );
        }
    }
}

#[test]
fn each_key_of_the_footer_does_something() {
    for name in STATES {
        let model = state(name);
        // Wide enough for each part.
        let line = help::footer(&model, u16::MAX);
        let parts: Vec<&str> = line.split(" | ").collect();
        for key in keys::contexts(&model)
            .iter()
            .flat_map(|context| keys::KEYS.iter().filter(move |key| key.context == *context))
            .filter(|key| parts.contains(&format!("{} {}", key.name, key.label).as_str()))
        {
            for code in key.codes {
                // Help and the copy text open at the top, so Up and PgUp stop there.
                let top = matches!(name, "help" | "copy")
                    && matches!(code, KeyCode::Up | KeyCode::PageUp);
                if top || END_STOPS.contains(&(name, *code)) {
                    continue;
                }
                let mut model = state(name);
                // The draw sets the limits of the scrolls.
                let before = fingerprint(&model);
                let flow = press(&mut model, *code);
                assert!(
                    !matches!(flow, Flow::Continue(None)) || fingerprint(&model) != before,
                    "{name}: the footer offers {code:?}, and it does nothing"
                );
            }
        }
    }
}

#[test]
fn a_waiting_retry_hides_the_keys_that_would_change_it() {
    for (name, hidden) in [
        ("retry", &["b broadcast", "F2 template"][..]),
        ("retry-to", &["Up/Down pick", "F2 template"][..]),
        ("retry-body", &["F2 template"][..]),
    ] {
        let line = help::footer(&state(name), u16::MAX);
        for part in hidden {
            assert!(!line.contains(part), "{name}: {line}");
        }
    }
    assert!(help::footer(&state("retry"), u16::MAX).contains("m message"));
    assert!(help::footer(&state("retry-body"), u16::MAX).contains("Enter send"));
}

#[test]
fn no_key_has_two_actions_in_the_live_contexts() {
    for name in STATES {
        let model = state(name);
        let mut seen: Vec<KeyCode> = Vec::new();
        for context in keys::contexts(&model) {
            for key in keys::KEYS.iter().filter(|key| key.context == *context) {
                for code in key.codes {
                    assert!(!seen.contains(code), "{name}: {code:?} has two actions");
                    seen.push(*code);
                }
            }
        }
    }
}

#[test]
fn the_help_lists_each_key_name_under_its_group() {
    let text = help::text();
    for key in keys::KEYS.iter().filter(|key| !key.help.is_empty()) {
        let title = keys::GROUPS
            .iter()
            .find(|(group, _)| *group == key.group)
            .map(|(_, title)| *title)
            .unwrap();
        let start = text.iter().position(|line| line == title).unwrap();
        assert!(
            text[start + 1..]
                .iter()
                .take_while(|line| line.starts_with("  "))
                .any(|line| line.contains(key.name) && line.ends_with(key.help)),
            "{title}: {}",
            key.name
        );
    }
}

#[test]
fn the_controls_of_the_docs_list_each_key_under_its_group() {
    let docs = include_str!("../../../docs/console.md").replace("\r\n", "\n");
    for key in keys::KEYS.iter().filter(|key| !key.help.is_empty()) {
        let title = keys::GROUPS
            .iter()
            .find(|(group, _)| *group == key.group)
            .map(|(_, title)| *title)
            .unwrap();
        let section = docs.split(&format!("\n### {title}\n")).nth(1).unwrap();
        let section = section.split("\n### ").next().unwrap();
        assert!(
            section.contains(&format!("| `{}`", key.name)),
            "{title}: {}",
            key.name
        );
    }
}

#[test]
fn the_footer_is_one_line_of_the_live_keys_at_each_width() {
    for name in STATES {
        let model = state(name);
        for width in 0..200 {
            let line = help::footer(&model, width);
            let fits = line.len() <= usize::from(width);
            assert!(
                fits || matches!(line.as_str(), "" | "? help" | "? close help"),
                "{name} {width}: {line}"
            );
        }
    }
    assert!(help::footer(&state("search"), 100).contains("Esc clear"));
    assert!(help::footer(&state("help"), 100).ends_with("? close help"));
}

#[test]
fn a_viewer_footer_does_not_offer_to_send() {
    let mut model = state("messages");
    model.can_send = false;
    let line = help::footer(&model, 250);
    assert!(
        !line.contains("message") && !line.contains("broadcast"),
        "{line}"
    );
}
