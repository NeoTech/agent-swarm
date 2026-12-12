//! Tests of the defects that the review of issue #314 found, with the Ratatui TestBackend.
use super::*;

fn plain(range: std::ops::RangeInclusive<u64>) -> Vec<Value> {
    range.map(|seq| envelope(&json!({"seq":seq}))).collect()
}

fn add(model: &mut Model, case: Value) {
    let mut messages: Vec<Value> = model.messages.iter().cloned().collect();
    messages.push(envelope(&case));
    snapshot(model, &messages);
}

#[test]
fn a_page_of_the_start_backlog_does_not_mark_a_message_read() {
    let mut model = viewer();
    let all: Vec<Value> = (1..=200)
        .map(|seq| envelope(&json!({"seq":seq,"notify":seq == 90})))
        .collect();
    // The broker gives the oldest page first and names the newest message of the channel.
    for page in all.chunks(100) {
        model
            .snapshot(
                json!({"broker_time":NOW,"last_seq":200,"agents":[],"leases":[],
                "messages":page}),
            )
            .unwrap();
        screen(&model, 120, 30);
    }
    assert!(header(&model).contains("bell 1"), "{}", header(&model));
}

#[test]
fn t_keeps_the_open_detail_on_its_message() {
    let mut model = viewer();
    let mut messages = plain(1..=4);
    messages[2]["reply_to"] = json!(1);
    snapshot(&mut model, &messages);
    // Message 3 is the last line of its thread.
    press(
        &mut model,
        &[KeyCode::Up, KeyCode::Enter, KeyCode::Char('t')],
    );
    assert_eq!(selected(&model), 3);
    add(&mut model, json!({"seq":5,"reply_to":1}));
    assert_eq!(selected(&model), 3);
}

#[test]
fn a_thread_that_started_after_the_cursor_left_keeps_its_place() {
    let mut model = viewer();
    snapshot(&mut model, &plain(1..=3));
    press(&mut model, &[KeyCode::Up]);
    add(&mut model, json!({"seq":4}));
    add(&mut model, json!({"seq":5}));
    press(&mut model, &[KeyCode::Down, KeyCode::Down]);
    assert_eq!(selected(&model), 4);
    add(&mut model, json!({"seq":6,"reply_to":4}));
    assert_eq!(seqs(&model), [1, 2, 3, 4, 6, 5]);
}

#[test]
fn the_new_count_stays_for_a_message_below_the_cursor() {
    let mut model = viewer();
    snapshot(&mut model, &plain(1..=3));
    press(&mut model, &[KeyCode::Up, KeyCode::Up]);
    add(&mut model, json!({"seq":4}));
    add(&mut model, json!({"seq":5,"reply_to":1}));
    // The lines are 1, 5, 2, 3, 4. The cursor goes to 5; message 4 is still below.
    press(&mut model, &[KeyCode::Down]);
    assert_eq!(selected(&model), 5);
    assert!(screen(&model, 120, 30).contains("1 new | End"));
    press(&mut model, &[KeyCode::Down; 3]);
    assert_eq!(selected(&model), 4);
    assert!(!screen(&model, 120, 30).contains("new | End"));
}

#[test]
fn the_new_count_stays_for_an_answer_above_the_screen() {
    for key in [KeyCode::Up, KeyCode::Down] {
        let mut model = viewer();
        snapshot(&mut model, &plain(1..=60));
        press(&mut model, &[KeyCode::Up; 3]);
        add(&mut model, json!({"seq":61,"reply_to":1}));
        press(&mut model, &[key]);
        assert!(!seqs(&model).contains(&61));
        let text = screen(&model, 120, 30);
        assert!(text.contains("1 new | End"), "{key:?}: {text}");
    }
}

#[test]
fn t_twice_under_an_open_detail_keeps_the_new_count() {
    let mut model = viewer();
    let mut messages = plain(1..=4);
    messages[2]["reply_to"] = json!(1);
    snapshot(&mut model, &messages);
    press(&mut model, &[KeyCode::Up, KeyCode::Enter]);
    add(&mut model, json!({"seq":5}));
    press(&mut model, &[KeyCode::Char('t'), KeyCode::Char('t')]);
    assert_eq!(selected(&model), 3);
    let text = screen(&model, 120, 30);
    assert!(text.contains("1 new | End"), "{text}");
}

#[test]
fn t_leaves_a_thread_that_shows_no_line() {
    let mut model = threaded();
    press(
        &mut model,
        &[KeyCode::Char('t'), KeyCode::Char('f'), KeyCode::Char('f')],
    );
    assert!(seqs(&model).is_empty());
    press(&mut model, &[KeyCode::Char('t')]);
    assert!(model.thread.is_none());
}

// Issue #463: the Fleet shows the client kinds of the shared cases, as the web Fleet does.
#[test]
fn the_fleet_shows_the_client_kinds_of_the_shared_cases() {
    for case in cases()["clients"].as_array().unwrap() {
        let label = case["label"].as_str().unwrap();
        let mut model = viewer();
        model
            .snapshot(
                json!({"broker_time":NOW,"last_seq":0,"messages":[],"leases":[],
                "agents":[{"agent_id":"kind-agent","role":"worker","live_state":"live",
                    "streams":1,"unread":0,"last_seen":"2027-01-01T23:55:00Z",
                    "clients":case["clients"]}]}),
            )
            .unwrap();
        let agent = model.agents()[0].clone();
        let summary: Vec<String> = super::super::fleet::summary(&model, &agent, &[])
            .iter()
            .map(ToString::to_string)
            .collect();
        let client: Vec<&String> = summary
            .iter()
            .filter(|line| line.starts_with("client: "))
            .collect();
        if label.is_empty() {
            assert!(client.is_empty(), "{case}: {summary:?}");
            continue;
        }
        assert_eq!(client, [&format!("client: {label}")], "{case}");
        let text = screen(&model, 180, 30);
        assert!(text.contains(label), "{case}\n{text}");
    }
}
