//! Tests of the event loop of `coor agent run` (NeoTech/agent-swarm#420): the lease key names, the line sink and the limits of one drain.

use super::super::record::{Log, LOG_FILE};
use super::super::soak::BEAT_S;
use super::*;
use std::cell::RefCell;

#[test]
fn a_lease_key_names_its_number_only() {
    assert!(key_names("issue:7", 7));
    assert!(key_names("pr:7", 7));
    assert!(key_names("7", 7));
    assert!(!key_names("issue:17", 7));
    assert!(!key_names("issue:7x", 7));
}

#[test]
fn the_sink_sends_full_lines_only() {
    let (tx, rx) = mpsc::sync_channel(8);
    let mut sink = Sink {
        buf: Vec::new(),
        tx,
        note: false,
    };
    sink.write_all(b"{\"a\":1}\n{\"b\"").unwrap();
    sink.write_all(b":2}\n").unwrap();
    let lines: Vec<String> = rx
        .try_iter()
        .map(|e| match e {
            Event::Line(t) => t,
            _ => String::new(),
        })
        .collect();
    assert_eq!(lines, ["{\"a\":1}", "{\"b\":2}"]);
    drop(rx);
    assert!(sink.write_all(b"x\n").is_err());
}

/// A drain with a fake clock: each event takes 60 s and writes no log
/// line. `order` records each event and each `alive` line in turn.
struct Stream {
    rx: Receiver<Event>,
    log: Log,
    clock: i64,
    order: RefCell<Vec<&'static str>>,
}

impl Drain for Stream {
    fn events(&self) -> &Receiver<Event> {
        &self.rx
    }
    fn handle(&mut self, _event: Event) {
        self.clock += 60;
        self.order.borrow_mut().push("event");
    }
    fn beat(&self) {
        if self.log.beat_at(self.clock, BEAT_S) {
            self.order.borrow_mut().push("alive");
        }
    }
    fn end_old_holds(&mut self) {}
}

#[test]
fn a_stream_of_events_with_no_pause_still_gets_an_alive_line() {
    // #328 (review NIT of PR #402): 30 events with no pause span 30 min.
    // The loop must write a record in each 10 min, not only at the end.
    let dir = std::env::temp_dir().join(format!("coor-drain-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let token = Token::new("coor_live_0123456789abcdef0123456789abcdef").unwrap();
    let (tx, rx) = mpsc::sync_channel(64);
    for i in 0..30 {
        tx.send(Event::Line(format!("ack {i} by other"))).unwrap();
    }
    drop(tx);
    let mut stream = Stream {
        rx,
        log: Log::new(&dir, token),
        clock: now(),
        order: RefCell::new(Vec::new()),
    };
    stream.drain();
    let order = stream.order.into_inner();
    assert_eq!(order.iter().filter(|w| **w == "event").count(), 30);
    // The first beat comes after the 10th event (BEAT_S = 600 s), not
    // after all 30.
    assert_eq!(BEAT_S, 600);
    let first_alive = order.iter().position(|w| *w == "alive");
    assert_eq!(first_alive, Some((BEAT_S / 60) as usize), "{order:?}");
    let text = std::fs::read_to_string(dir.join(LOG_FILE)).unwrap();
    assert!(text.lines().any(|l| l.ends_with(" alive")), "{text}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn one_drain_takes_at_most_drain_max_events() {
    // A stream with no pause must not keep pump from its caller.
    let dir = std::env::temp_dir().join(format!("coor-drain-max-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let token = Token::new("coor_live_0123456789abcdef0123456789abcdef").unwrap();
    let total = DRAIN_MAX + 10;
    let (tx, rx) = mpsc::sync_channel(total);
    for i in 0..total {
        tx.send(Event::Line(format!("ack {i} by other"))).unwrap();
    }
    drop(tx);
    let mut stream = Stream {
        rx,
        log: Log::new(&dir, token),
        clock: now(),
        order: RefCell::new(Vec::new()),
    };
    let events = |s: &Stream| s.order.borrow().iter().filter(|w| **w == "event").count();
    stream.drain();
    assert_eq!(events(&stream), DRAIN_MAX);
    stream.drain();
    assert_eq!(events(&stream), total);
    std::fs::remove_dir_all(dir).unwrap();
}
