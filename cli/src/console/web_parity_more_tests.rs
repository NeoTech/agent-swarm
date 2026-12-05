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
    assert!(screen(&model, 120, 30).contains("2 new | End"));
    press(&mut model, &[KeyCode::Down; 3]);
    assert_eq!(selected(&model), 4);
    assert!(!screen(&model, 120, 30).contains("new | End"));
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
