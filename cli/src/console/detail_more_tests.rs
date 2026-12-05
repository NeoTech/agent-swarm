//! More tests of issue #312: refusals of `a`, the copy, the scroll, queue events and links.
use super::{fixture, lease_message, message, open_agent, press, screen};
use super::{Mode, Model};
use crossterm::event::KeyCode;
use serde_json::json;

const A: KeyCode = KeyCode::Char('a');
const Y: KeyCode = KeyCode::Char('y');

fn footer(model: &Model) -> String {
    screen(model, 200, 40)
}

#[test]
fn a_keeps_a_draft_to_a_different_recipient() {
    let mut model = fixture(vec![message(1, "al", "all", "question")]);
    (model.target, model.body) = ("bravo".into(), "my text".into());
    press(&mut model, &[A]);
    assert!(model.mode == Mode::Browse);
    assert_eq!(
        (model.target.as_str(), model.body.as_str()),
        ("bravo", "my text")
    );
    assert!(footer(&model).contains("A draft to bravo is open."));
    // The same recipient opens the draft.
    model.target = "al".into();
    press(&mut model, &[A]);
    assert!(model.mode == Mode::Compose);
    assert_eq!(model.body, "my text");
}

#[test]
fn a_refuses_the_broker_and_a_viewer() {
    let mut model = fixture(vec![message(1, "broker", "all", "hello")]);
    press(&mut model, &[A]);
    assert!(model.mode == Mode::Browse);
    assert!(footer(&model).contains("This sender takes no answer."));
    let mut model = fixture(vec![message(1, "al", "all", "hello")]);
    model.can_send = false;
    press(&mut model, &[A]);
    assert!(model.mode == Mode::Browse && model.target.is_empty());
}

#[test]
fn no_action_runs_from_message_text() {
    let body = "a y x q m b \u{1b}]52;c;ZXZpbA==\u{7} https://evil.example/pull/1";
    let mut model = fixture(vec![message(1, "al", "all", body)]);
    model.terminal_copies = true;
    press(&mut model, &[KeyCode::Enter]);
    let text = screen(&model, 120, 40);
    assert!(
        model.mode == Mode::Browse && model.clipboard.is_none(),
        "{text}"
    );
    // A message text never makes a link.
    assert!(model.links.borrow().is_empty());
}

#[test]
fn y_copies_the_url_with_osc_52_and_shows_the_text_the_second_time() {
    let mut model = fixture(vec![lease_message(1, "al", "issue:41")]);
    model.terminal_copies = true;
    press(&mut model, &[Y]);
    // base64 of https://github.com/example/repo/issues/41
    let sequence = "\u{1b}]52;c;aHR0cHM6Ly9naXRodWIuY29tL2V4YW1wbGUvcmVwby9pc3N1ZXMvNDE=\u{7}";
    assert_eq!(model.clipboard.take().as_deref(), Some(sequence));
    assert!(footer(&model).contains("Copy of the URL sent"));
    press(&mut model, &[Y]);
    assert!(model.clipboard.is_none());
    let text = screen(&model, 120, 40);
    assert!(text.contains("Select the text to copy it"), "{text}");
    assert!(
        text.contains("https://github.com/example/repo/issues/41"),
        "{text}"
    );
    assert!(!text.contains("Fleet ("), "{text}");
    press(&mut model, &[KeyCode::Esc]);
    assert!(screen(&model, 120, 40).contains("Fleet ("));
}

#[test]
fn y_shows_the_clean_body_when_the_terminal_cannot_copy() {
    let mut model = fixture(vec![message(1, "al", "all", "rm\u{1b}[2J -i\nsecond\n\n")]);
    press(&mut model, &[Y]);
    assert!(model.clipboard.is_none());
    assert_eq!(model.copy_text.as_deref(), Some("rm[2J -i\nsecond"));
}

#[test]
fn a_queue_event_shows_its_fields_and_the_pr_url() {
    let mut event = message(1, "broker", "al", "");
    event["kind"] = json!("event");
    event["event"] = json!("review_reserved");
    event["body"] = json!(r#"{"kind":"review","pr":77,"key":null,"reason":"next"}"#);
    let mut model = fixture(vec![event]);
    press(&mut model, &[KeyCode::Enter]);
    let text = screen(&model, 120, 40);
    for part in [
        "event: review_reserved",
        "queue:",
        "pr: 77",
        "reason: next",
        "https://github.com/example/repo/pull/77",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
}

#[test]
fn the_page_keys_scroll_an_open_detail_and_the_cursor_stays() {
    let body: String = (1..=80).map(|n| format!("row-{n:02}\n")).collect();
    let mut model = fixture(vec![
        message(1, "al", "all", &body),
        message(2, "al", "all", "newest"),
    ]);
    press(&mut model, &[KeyCode::Up, KeyCode::Enter]);
    let text = screen(&model, 120, 40);
    assert!(
        text.contains("row-01") && !text.contains("row-80"),
        "{text}"
    );
    assert!(text.contains("PgUp/PgDn scroll"), "{text}");
    press(&mut model, &[KeyCode::PageDown; 4]);
    let text = screen(&model, 120, 40);
    assert!(text.contains("row-80"), "{text}");
    assert!(text.contains("Message 1"), "{text}");
    press(&mut model, &[KeyCode::PageUp; 4]);
    assert!(screen(&model, 120, 40).contains("seq: 1"));
    // Another message starts at its top.
    press(&mut model, &[KeyCode::PageDown, KeyCode::Down, KeyCode::Up]);
    assert!(screen(&model, 120, 40).contains("seq: 1"));
}

#[test]
fn a_long_agent_detail_scrolls_to_its_last_message() {
    let messages = (1..=10)
        .map(|seq| message(seq, "alpha", "al", &format!("note-{seq:02}")))
        .collect();
    let mut model = fixture(messages);
    open_agent(&mut model, 0);
    screen(&model, 80, 16);
    for _ in 0..4 {
        model.key(KeyCode::PageDown).unwrap();
    }
    let text = screen(&model, 80, 16);
    assert!(text.contains("note-10"), "{text}");
    assert_eq!(model.agent(), "alpha");
}

#[test]
fn a_wide_terminal_opens_the_message_in_the_third_column() {
    let mut model = fixture(vec![message(1, "al", "all", "wide-body")]);
    screen(&model, 180, 50);
    model.key(KeyCode::Enter).unwrap();
    let text = screen(&model, 180, 50);
    assert!(text.contains("Message 1 | Esc closes"), "{text}");
    assert!(text.contains("Messages (1)"), "{text}");
}

#[test]
fn each_url_of_a_detail_is_a_link_at_its_cells_unless_a_box_covers_it() {
    let mut model = fixture(vec![lease_message(1, "al", "issue:41")]);
    press(&mut model, &[KeyCode::Enter]);
    // The narrow third column cuts the URL into two rows.
    for (width, height) in [(120, 40), (160, 40), (60, 30)] {
        let text = screen(&model, width, height);
        let rows: Vec<Vec<char>> = text.lines().map(|row| row.chars().collect()).collect();
        let spots = model.links.borrow().clone();
        let url = "https://github.com/example/repo/issues/41";
        assert!(!spots.is_empty(), "{width}: {text}");
        for spot in &spots {
            assert_eq!(spot.url, url);
            let shown: String = rows[usize::from(spot.y)]
                .iter()
                .skip(usize::from(spot.x))
                .take(spot.text.chars().count())
                .collect();
            assert_eq!(shown, spot.text, "{width}: {text}");
        }
        let whole: String = spots.iter().map(|spot| spot.text.as_str()).collect();
        assert_eq!(whole, url);
    }
    press(&mut model, &[KeyCode::Char('?')]);
    screen(&model, 120, 40);
    assert!(model.links.borrow().is_empty());
}
