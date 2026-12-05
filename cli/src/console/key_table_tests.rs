//! Tests of the key table (issue #311): the handlers act only on listed keys, and no key has two actions.
use super::{
    audit, help, keys,
    model::{Mode, Model},
    quit::{self, Flow},
    view,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, Terminal};
use serde_json::json;

/// Each state with its own set of live keys.
const STATES: [&str; 11] = [
    "messages", "leases", "audit", "detail", "help", "search", "to", "body", "confirm", "quit",
    "sending",
];

fn state(name: &str) -> Model {
    let mut model = Model::new("example/repo");
    model
        .snapshot(json!({
            "broker_time": 1_798_848_000_000_i64, "last_seq": 1,
            "agents": [{"agent_id":"one","role":"worker"}, {"agent_id":"two","role":"worker"}],
            "messages": [{"v":1,"seq":1,"channel":"example/repo","kind":"msg","ts":"time",
                "from":"one","to":"all","body":"hello"}],
        }))
        .unwrap();
    // A draft, so that `q` and each edit key have something to act on.
    model.target = "one".into();
    model.body = "text".into();
    model.search = "o".into();
    model.selected = 1;
    model.scroll = 1;
    match name {
        "leases" => model.panel = 1,
        "audit" => model.panel = audit::PANEL,
        "detail" => model.expanded = true,
        "help" => model.help = true,
        "search" => model.mode = Mode::Search,
        "to" => model.mode = Mode::Target,
        "body" => model.mode = Mode::Compose,
        "confirm" => model.mode = Mode::Confirm,
        "quit" => model.mode = Mode::Quit,
        "sending" => model.mode = Mode::Sending,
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
                model.scroll,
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
            let text = matches!(name, "search" | "to" | "body") && matches!(code, KeyCode::Char(_));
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
