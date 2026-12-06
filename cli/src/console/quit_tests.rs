//! Tests of the status line and the draft on quit (NeoTech/agent-swarm#313) with the Ratatui TestBackend.
use super::{
    super::{ended, view},
    on_key, Flow,
};
use crate::console::model::{Mode, Model};
use crate::{
    channel::Channel, credentials::Token, endpoint::Endpoint, error::CoorError, settings::Settings,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, buffer::Cell, Terminal};
use serde_json::json;
use std::time::{Duration, Instant};

const TOKEN: &str = "coor1.0123456789abcdef.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn snapshot() -> serde_json::Value {
    json!({"agents":[{"agent_id":"one","role":"worker"}],"last_seq":0,"messages":[]})
}

fn fixture() -> Model {
    let mut model = Model::new("example/repo");
    model.snapshot(snapshot()).unwrap();
    model
}

fn with_draft(target: &str, body: &str) -> Model {
    let mut model = fixture();
    model.target = target.into();
    model.body = body.into();
    model
}

fn screen(model: &Model) -> String {
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| view::draw(frame, model)).unwrap();
    let cells = &terminal.backend().buffer().content;
    cells
        .chunks(100)
        .map(|row| row.iter().map(Cell::symbol).collect::<String>() + "\n")
        .collect()
}

/// The status box: the last four rows of the screen.
fn status_box(model: &Model) -> String {
    let shown = screen(model);
    shown.lines().skip(26).collect()
}

struct Home(Settings, Token);
impl Home {
    fn new() -> Self {
        let home = std::env::temp_dir().join(format!(
            "coor-quit-{}-{}",
            std::process::id(),
            crate::message::new_nonce().unwrap()
        ));
        crate::cursor::create_private_dir(&home).unwrap();
        let settings = Settings {
            home,
            endpoint: Endpoint::parse("https://coor.example.workers.dev/").unwrap(),
            channel: Channel::parse("example/repo").unwrap(),
            agent_id: None,
            groups: vec![],
        };
        Home(settings, Token::new(TOKEN).unwrap())
    }
    fn press(&self, model: &mut Model, code: KeyCode, modifiers: KeyModifiers) -> Flow {
        let keep = |draft: &ended::Draft| ended::keep_note(&self.0, &self.1, draft);
        on_key(model, KeyEvent::new(code, modifiers), &keep).unwrap()
    }
    fn key(&self, model: &mut Model, code: KeyCode) -> Flow {
        self.press(model, code, KeyModifiers::NONE)
    }
    /// The text of each `.refused` outbox entry; any other entry fails the test.
    fn kept(&self) -> Vec<String> {
        std::fs::read_dir(self.0.home.join("outbox"))
            .map(|dir| {
                dir.map(|item| item.unwrap().path())
                    .filter(|path| path.extension().is_none_or(|ext| ext != "lock"))
                    .map(|path| {
                        assert_eq!(path.extension().unwrap(), "refused", "{path:?}");
                        std::fs::read_to_string(path).unwrap()
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0.home);
    }
}

#[test]
fn a_snapshot_after_a_send_keeps_the_send_result_on_screen() {
    let mut model = with_draft("one", "rebase please");
    model.sent(Ok(()));
    model.snapshot(snapshot()).unwrap();
    let shown = screen(&model);
    assert!(shown.contains("Sent to one. Message stored."), "{shown}");
    assert!(shown.contains("Feed current."), "{shown}");
}

#[test]
fn a_snapshot_keeps_the_reason_of_a_refused_send_on_screen() {
    let mut model = with_draft("one", "rebase please");
    model.sent(Err(CoorError::Transport("no route".into())));
    model.snapshot(snapshot()).unwrap();
    let shown = screen(&model);
    assert!(shown.contains("connection failed: no route"), "{shown}");
}

#[test]
fn a_result_goes_away_after_30_seconds_and_a_question_stays() {
    let mut model = with_draft("one", "rebase please");
    let before = Instant::now();
    model.sent(Ok(()));
    model.expire(before + Duration::from_secs(29));
    assert!(screen(&model).contains("Sent to one. Message stored."));
    model.expire(Instant::now() + Duration::from_secs(30));
    assert!(!screen(&model).contains("Sent to one."));
    assert!(screen(&model).contains("Feed current."));
    let mut model = with_draft("all", "text");
    model.mode = Mode::Compose;
    model.key(KeyCode::Enter).unwrap();
    model.expire(Instant::now() + Duration::from_secs(3600));
    assert!(screen(&model).contains("Send to the whole fleet?"));
}

#[test]
fn a_failed_health_read_is_one_mark_apart_from_the_other_status_parts() {
    let mut model = with_draft("one", "rebase please");
    model.sent(Ok(()));
    for _ in 0..3 {
        model.health_read(Err(CoorError::BrokerUnreachable("HTTP 503".into())));
    }
    let shown = screen(&model);
    assert_eq!(shown.matches("Health unavailable").count(), 1, "{shown}");
    assert!(shown.contains("Sent to one. Message stored."), "{shown}");
    model.snapshot(snapshot()).unwrap();
    assert!(screen(&model).contains("Health unavailable"));
    model.health_read(Ok(json!({"version":"0.0.0","commit":"abcdef0"})));
    assert!(!screen(&model).contains("Health unavailable"));
}

#[test]
fn a_suspension_shows_the_reason_keeps_the_draft_and_a_good_snapshot_clears_it() {
    // Issue #303: the suspension text goes through the status-line model of #313.
    let mut model = with_draft("one", "rebase please");
    model.say("Draft kept. Press m to edit.".into());
    model.feed_failed(&CoorError::Refused {
        status: 403,
        code: "session_suspended".into(),
        message: "session suspended: GitHub is not available. No action is needed.".into(),
    });
    let shown = screen(&model);
    assert!(
        shown.contains("session suspended: GitHub is not available."),
        "{shown}"
    );
    assert!(
        shown.contains("The console tries again every 30"),
        "{shown}"
    );
    assert!(shown.contains("Draft kept. Press m to edit."), "{shown}");
    assert!(!shown.contains("Feed current."), "{shown}");
    assert_eq!(
        (model.target.as_str(), model.body.as_str()),
        ("one", "rebase please")
    );
    model.snapshot(snapshot()).unwrap();
    let shown = screen(&model);
    assert!(!shown.contains("session suspended"), "{shown}");
    assert!(shown.contains("Feed current."), "{shown}");
}

#[test]
fn q_with_a_draft_asks_first_and_the_draft_is_in_the_outbox_after_the_quit() {
    let home = Home::new();
    let mut model = with_draft("one", "please stop after this PR");
    let first = home.key(&mut model, KeyCode::Char('q'));
    assert!(matches!(first, Flow::Continue(None)), "q quit at once");
    let question = "Unsent draft to one. q again quits and keeps it in the outbox; Esc returns.";
    assert!(screen(&model).contains(question), "{}", screen(&model));
    assert!(home.kept().is_empty());
    // A snapshot must not remove the question.
    model.snapshot(snapshot()).unwrap();
    assert!(screen(&model).contains(question));
    let Flow::Quit(Some(note)) = home.key(&mut model, KeyCode::Char('q')) else {
        panic!("the second q does not quit with a note");
    };
    assert!(note.contains(".refused"), "{note}");
    let kept = home.kept();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].contains("please stop after this PR") && kept[0].contains(r#""to":"one""#));
}

#[test]
fn esc_returns_from_the_question_and_keeps_the_draft_in_the_console() {
    let home = Home::new();
    let mut model = with_draft("one", "text");
    home.key(&mut model, KeyCode::Char('q'));
    // Other keys do not answer the question.
    let other = home.key(&mut model, KeyCode::Char('x'));
    assert!(matches!(other, Flow::Continue(None)));
    let escape = home.key(&mut model, KeyCode::Esc);
    assert!(matches!(escape, Flow::Continue(None)));
    assert!(model.mode == Mode::Browse);
    assert_eq!(model.body, "text");
    assert!(screen(&model).contains("Draft kept. Press m to edit."));
    assert!(home.kept().is_empty());
}

#[test]
fn ctrl_c_keeps_the_draft_without_a_question_in_each_mode() {
    for mode in [Mode::Browse, Mode::Target, Mode::Compose, Mode::Search] {
        let home = Home::new();
        let mut model = with_draft("all", "kept text");
        model.mode = mode;
        let flow = home.press(&mut model, KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(matches!(flow, Flow::Quit(Some(_))));
        assert_eq!(home.kept().len(), 1);
    }
}

#[test]
fn q_without_a_draft_quits_at_once_and_writes_nothing() {
    let home = Home::new();
    for body in ["", "  "] {
        let mut model = with_draft("one", body);
        let flow = home.key(&mut model, KeyCode::Char('q'));
        assert!(matches!(flow, Flow::Quit(None)));
    }
    assert!(home.kept().is_empty());
}

#[test]
fn q_stays_in_the_console_when_the_draft_cannot_be_kept() {
    let mut model = with_draft("one", "text");
    let keep = |_: &ended::Draft| Err(CoorError::Io("disk full".into()));
    let q = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
    on_key(&mut model, q, &keep).unwrap();
    let second = on_key(&mut model, q, &keep).unwrap();
    assert!(matches!(second, Flow::Continue(None)));
    assert_eq!(model.body, "text");
    assert!(
        screen(&model).contains("disk full"),
        "{}",
        status_box(&model)
    );
    // Ctrl-C still quits, and it says that the draft is not kept.
    let stop = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    let err = on_key(&mut model, stop, &keep).err().unwrap();
    assert!(err.to_string().contains("could not be kept"), "{err}");
}

#[test]
fn a_token_in_a_draft_reaches_neither_the_status_line_nor_the_disk() {
    let home = Home::new();
    for (target, body) in [(TOKEN, "text"), ("one", TOKEN)] {
        let mut model = with_draft(target, body);
        home.key(&mut model, KeyCode::Char('q'));
        let asked = status_box(&model);
        assert!(!asked.contains("AAAAAAAA"), "{asked}");
        let second = home.key(&mut model, KeyCode::Char('q'));
        assert!(matches!(second, Flow::Continue(None)), "{asked}");
        let refused = status_box(&model);
        assert!(
            refused.contains("token") && !refused.contains("AAAAAAAA"),
            "{refused}"
        );
    }
    assert!(home.kept().is_empty());
}
