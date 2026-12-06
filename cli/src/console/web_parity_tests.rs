//! Tests of the bell, the threads, the Outdated filter and the fleet sort (issue #314) with the Ratatui TestBackend; shared cases in schema/console-view-cases.json.
use super::{model::Model, view};
use crossterm::event::KeyCode;
use ratatui::{backend::TestBackend, Terminal};
use serde_json::{json, Value};

const NOW: i64 = 1_798_848_000_000;

fn cases() -> Value {
    serde_json::from_str(include_str!("../../../schema/console-view-cases.json")).unwrap()
}

/// A full envelope from the few fields of a shared case.
fn envelope(case: &Value) -> Value {
    let seq = case["seq"].as_u64().unwrap();
    let mut message = json!({"v":1,"channel":"example/repo","kind":"msg",
        "ts":"2027-01-01T23:55:00Z","from":"agent","to":"all","body":format!("body-{seq}.")});
    for (key, value) in case.as_object().unwrap() {
        message[key] = value.clone();
    }
    message
}

fn snapshot(model: &mut Model, messages: &[Value]) {
    let last = messages.last().map_or(json!(0), |m| m["seq"].clone());
    model
        .snapshot(
            json!({"broker_time":NOW,"last_seq":last,"agents":[],"leases":[],
            "messages":messages}),
        )
        .unwrap();
}

fn screen(model: &Model, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| view::draw(frame, model)).unwrap();
    terminal
        .backend()
        .buffer()
        .content
        .chunks(usize::from(width))
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn header(model: &Model) -> String {
    screen(model, 120, 30).lines().next().unwrap().to_owned()
}

/// Each key comes after a draw, as in the event loop.
fn press(model: &mut Model, keys: &[KeyCode]) {
    for key in keys {
        screen(model, 120, 30);
        model.key(*key).unwrap();
    }
}

fn typed(model: &mut Model, text: &str) {
    for c in text.chars() {
        press(model, &[KeyCode::Char(c)]);
    }
}

fn viewer() -> Model {
    let mut model = Model::new("example/repo");
    model.me = cases()["viewer"].as_str().unwrap().to_owned();
    model
}

/// The seqs of the message lines on the screen, from the top, with the mark of an answer.
fn lines(model: &Model) -> Vec<(u64, bool)> {
    screen(model, 120, 30)
        .lines()
        // The header can show the search text.
        .skip(1)
        .filter_map(|row| {
            let (_, after) = row.split_once("body-")?;
            let seq = after.split('.').next()?.parse().ok()?;
            Some((seq, row.contains('↳')))
        })
        .collect()
}

fn seqs(model: &Model) -> Vec<u64> {
    lines(model).into_iter().map(|(seq, _)| seq).collect()
}

fn selected(model: &Model) -> u64 {
    model.selected_message().unwrap()["seq"].as_u64().unwrap()
}

#[test]
fn the_bell_counts_the_shared_cases_until_the_list_shows_them() {
    let shared = cases();
    let messages: Vec<Value> = shared["bell"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        // Another kind needs no other field for the bell.
        .map(envelope)
        .collect();
    let unread = shared["bell"]["unread"].as_array().unwrap().len();
    let mut model = viewer();
    // The Leases view shows no message.
    press(&mut model, &[KeyCode::Char('2')]);
    snapshot(&mut model, &messages);
    let text = header(&model);
    assert!(text.contains(&format!("bell {unread}")), "{text}");
    press(&mut model, &[KeyCode::Char('1')]);
    // The list shows each message, so the mark clears.
    let text = header(&model);
    assert!(!text.contains("bell"), "{text}");
}

/// 60 messages; 5 and 40 are person messages, above the newest page.
fn long_feed() -> Vec<Value> {
    (1..=60)
        .map(|seq| match seq {
            5 | 40 => envelope(&json!({"seq":seq,"notify":true})),
            _ => envelope(&json!({"seq":seq})),
        })
        .collect()
}

#[test]
fn n_goes_to_the_oldest_unread_person_message() {
    let mut model = viewer();
    press(&mut model, &[KeyCode::Char('2')]);
    snapshot(&mut model, &long_feed());
    assert!(header(&model).contains("bell 2"), "{}", header(&model));
    press(&mut model, &[KeyCode::Char('n')]);
    assert_eq!(selected(&model), 5);
    assert!(header(&model).contains("bell 1"), "{}", header(&model));
    press(&mut model, &[KeyCode::Char('n')]);
    assert_eq!(selected(&model), 40);
    assert!(!header(&model).contains("bell"), "{}", header(&model));
}

#[test]
fn n_removes_a_view_filter_that_hides_the_message() {
    let mut model = viewer();
    press(&mut model, &[KeyCode::Char('2'), KeyCode::Char('/')]);
    typed(&mut model, "body-60");
    press(&mut model, &[KeyCode::Enter]);
    snapshot(&mut model, &long_feed());
    press(&mut model, &[KeyCode::Char('n')]);
    assert_eq!(selected(&model), 5);
    assert!(model.search.is_empty());
}

#[test]
fn a_message_under_a_box_stays_unread() {
    let mut model = viewer();
    model.help = true;
    snapshot(&mut model, &[envelope(&json!({"seq":1,"notify":true}))]);
    assert!(header(&model).contains("bell 1"), "{}", header(&model));
    model.help = false;
    assert!(!header(&model).contains("bell"), "{}", header(&model));
}

fn home() -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "coor-parity-{}-{}",
        std::process::id(),
        crate::message::new_nonce().unwrap()
    ));
    std::fs::create_dir(&path).unwrap();
    path
}

#[test]
fn a_seen_mark_stays_for_the_same_channel_and_identity_only() {
    let home = home();
    let messages = [envelope(&json!({"seq":1,"notify":true}))];
    let mut first = viewer();
    snapshot(&mut first, &messages);
    screen(&first, 120, 30);
    first.save_filters(&home).unwrap();
    let again = |me: &str| {
        let mut model = viewer();
        model.me = me.to_owned();
        model.restore_filters(&home).unwrap();
        press(&mut model, &[KeyCode::Char('2')]);
        snapshot(&mut model, &messages);
        model
    };
    let same = again(cases()["viewer"].as_str().unwrap());
    assert!(!header(&same).contains("bell"), "{}", header(&same));
    let other = again("gh-9.console");
    assert!(header(&other).contains("bell 1"), "{}", header(&other));
    // A save of the second identity keeps the marks of the first one.
    other.save_filters(&home).unwrap();
    let same = again(cases()["viewer"].as_str().unwrap());
    assert!(!header(&same).contains("bell"), "{}", header(&same));
    std::fs::remove_dir_all(home).unwrap();
}

fn threaded() -> Model {
    let messages: Vec<Value> = cases()["threads"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(envelope)
        .collect();
    let mut model = viewer();
    snapshot(&mut model, &messages);
    model
}

#[test]
fn answers_show_under_their_message_as_the_shared_cases() {
    let threads: Vec<Vec<u64>> =
        serde_json::from_value(cases()["threads"]["threads"].clone()).unwrap();
    // The web console puts the newest thread first; here the newest is last.
    let want: Vec<(u64, bool)> = threads
        .iter()
        .rev()
        .flat_map(|thread| thread.iter().enumerate().map(|(n, seq)| (*seq, n > 0)))
        .collect();
    assert_eq!(lines(&threaded()), want);
}

#[test]
fn t_shows_only_the_thread_of_the_message_and_keeps_the_cursor() {
    let mut model = threaded();
    // Up from the newest line (8) gives the answer 4 of the same thread.
    press(&mut model, &[KeyCode::Up, KeyCode::Char('t')]);
    assert_eq!(seqs(&model), [1, 3, 4, 8]);
    assert_eq!(selected(&model), 4);
    assert!(header(&model).contains("thread 1"), "{}", header(&model));
    press(&mut model, &[KeyCode::Char('t')]);
    assert_eq!(seqs(&model).len(), 8);
    assert_eq!(selected(&model), 4);
    press(&mut model, &[KeyCode::Char('t'), KeyCode::Char('c')]);
    assert_eq!(seqs(&model).len(), 8);
}

#[test]
fn a_new_answer_does_not_move_the_lines_above_a_cursor_that_left_the_newest() {
    let mut model = threaded();
    press(&mut model, &[KeyCode::Up, KeyCode::Up, KeyCode::Up]);
    let before = seqs(&model);
    let at = selected(&model);
    let mut messages: Vec<Value> = model.messages.iter().cloned().collect();
    // A new answer to the oldest thread of the screen.
    messages.push(envelope(&json!({"seq":9,"reply_to":5})));
    snapshot(&mut model, &messages);
    let after = seqs(&model);
    assert_eq!(selected(&model), at);
    let old: Vec<u64> = after.iter().copied().filter(|seq| *seq != 9).collect();
    assert_eq!(old, before);
    assert!(screen(&model, 120, 30).contains("1 new | End"));
    // Following again, the thread with the newest message is last.
    press(&mut model, &[KeyCode::End]);
    assert_eq!(seqs(&model)[8..], [9]);
    assert_eq!(seqs(&model)[7], 5);
}

#[test]
fn the_last_line_of_held_threads_is_not_the_newest_message() {
    let mut model = threaded();
    press(&mut model, &[KeyCode::Up, KeyCode::Up, KeyCode::Up]);
    let mut messages: Vec<Value> = model.messages.iter().cloned().collect();
    messages.push(envelope(&json!({"seq":9,"reply_to":5})));
    snapshot(&mut model, &messages);
    // Down to the last line (8): the cursor stays on it, and the lines do not move.
    let before = seqs(&model);
    press(&mut model, &[KeyCode::Down; 8]);
    assert_eq!(selected(&model), 8);
    assert_eq!(seqs(&model), before);
    press(&mut model, &[KeyCode::End]);
    assert_eq!(selected(&model), 9);
}

#[test]
fn the_search_keeps_a_thread_whole() {
    let mut model = threaded();
    press(&mut model, &[KeyCode::Char('/')]);
    typed(&mut model, "body-3.");
    press(&mut model, &[KeyCode::Enter]);
    assert_eq!(seqs(&model), [1, 3, 4, 8]);
}

/// Broker order zed, amy, bob.
fn fleet() -> Model {
    let mut model = viewer();
    model
        .snapshot(json!({"broker_time":NOW,"last_seq":0,"messages":[],
            "broker":{"version":"0.2.0","commit":"abc"},
            "agents":[
                {"agent_id":"zed","role":"worker","last_seen":"2027-01-01T23:00:00Z","client_version":"0.1.0"},
                {"agent_id":"amy","role":"worker","last_seen":"2027-01-01T22:00:00Z","client_version":"0.2.0"},
                {"agent_id":"bob","role":"worker","last_seen":"2027-01-01T23:30:00Z","client_version":"0.2.0-dev"}
            ],
            "leases":[
                {"key":"issue:5","kind":"review","holder":"amy","taken_ms":NOW,"expires_ms":NOW+900_000},
                {"key":"issue:7","kind":"fixup","holder":"bob","taken_ms":NOW,"expires_ms":NOW+900_000}
            ]}))
        .unwrap();
    model
}

fn ids(model: &Model) -> Vec<String> {
    model
        .agents()
        .iter()
        .map(|a| a["agent_id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn o_shows_only_outdated_agents_and_the_console_saves_it() {
    let mut model = fleet();
    press(&mut model, &[KeyCode::Char('o')]);
    assert_eq!(ids(&model), ["zed"]);
    assert!(header(&model).contains("outdated"), "{}", header(&model));
    let home = home();
    model.save_filters(&home).unwrap();
    let mut next = fleet();
    next.restore_filters(&home).unwrap();
    assert_eq!(ids(&next), ["zed"]);
    press(&mut next, &[KeyCode::Char('c')]);
    assert_eq!(ids(&next).len(), 3);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn capital_s_cycles_the_sort_and_keeps_the_selected_agent() {
    let mut model = fleet();
    model.selected = 1;
    for (title, want) in [
        ("by name", ["amy", "bob", "zed"]),
        ("by last seen", ["bob", "zed", "amy"]),
        ("by Doing", ["amy", "bob", "zed"]),
    ] {
        press(&mut model, &[KeyCode::Char('S')]);
        assert_eq!(ids(&model), want, "{title}");
        assert_eq!(model.agent(), "amy", "{title}");
        let text = screen(&model, 120, 30);
        assert!(text.contains(title), "{text}");
    }
    let home = home();
    model.save_filters(&home).unwrap();
    let mut next = fleet();
    next.restore_filters(&home).unwrap();
    assert_eq!(ids(&next), ["amy", "bob", "zed"]);
    // `c` clears filters, not the order.
    press(&mut next, &[KeyCode::Char('c')]);
    assert_eq!(ids(&next), ["amy", "bob", "zed"]);
    press(&mut next, &[KeyCode::Char('S')]);
    assert_eq!(ids(&next), ["zed", "amy", "bob"]);
    std::fs::remove_dir_all(home).unwrap();
}

// The review notes of #324.

#[test]
fn page_keys_move_the_cursor_when_the_open_detail_is_short() {
    let mut model = viewer();
    snapshot(&mut model, &long_feed());
    press(&mut model, &[KeyCode::Up, KeyCode::Enter]);
    assert_eq!(selected(&model), 59);
    press(&mut model, &[KeyCode::PageUp]);
    assert!(selected(&model) < 59, "{}", selected(&model));
}

#[test]
fn a_wide_screen_has_one_thick_border() {
    let mut model = viewer();
    snapshot(&mut model, &long_feed());
    screen(&model, 180, 40);
    model.key(KeyCode::Enter).unwrap();
    let text = screen(&model, 180, 40);
    assert!(text.contains("Esc closes"), "{text}");
    assert_eq!(text.matches('┏').count(), 1, "{text}");
}

#[path = "web_parity_more_tests.rs"]
mod more;
