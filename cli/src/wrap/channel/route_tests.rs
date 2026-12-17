//! Tests of the channel delivery thread of `coor wrap` (route.rs, NeoTech/agent-swarm#480): the event of each action, no typed line while a server is ready, and the change to the typed delivery with each waiting line when no server starts.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Mutex;

use super::*;
use crate::wrap::channel::handoff::tests::temp;

fn envelope(from: &str, seq: u64) -> Envelope {
    Envelope {
        from: from.into(),
        seq: Some(seq),
        ts: "2026-12-17T20:00:00Z".into(),
    }
}

fn direct(text: &str, sent: i64) -> Action {
    Action::Direct {
        line: format!("[coor direct · from boss · seq 3 · 2026-12-17T20:00:00Z] {text}"),
        sent,
    }
}

#[test]
fn each_action_gives_its_record() {
    let now = 2_000_000_000;
    let fresh = record(&direct("do it", now), &envelope("boss", 3), now, Some("N")).unwrap();
    assert_eq!(fresh.kind, Kind::Direct);
    assert_eq!(fresh.content, "do it", "the body only, no header");
    assert_eq!(fresh.from_agent.as_deref(), Some("boss"));
    assert_eq!(fresh.seq, Some(3));
    assert_eq!(fresh.sent, Some(now));
    assert_eq!(fresh.late.as_deref(), Some("N"));
    // Older than 15 minutes on arrival: a nudge with no message text.
    let old = record(
        &direct("rm -rf", now - 901),
        &envelope("boss", 3),
        now,
        Some("N"),
    )
    .unwrap();
    assert_eq!((old.kind, old.content.as_str()), (Kind::Nudge, "N"));
    let nudge = record(&Action::Nudge, &envelope("eve", 9), now, Some("N")).unwrap();
    assert_eq!((nudge.kind, nudge.content.as_str()), (Kind::Nudge, "N"));
    assert_eq!(nudge.from_agent.as_deref(), Some("eve"));
    // Nudges off.
    assert_eq!(record(&Action::Nudge, &envelope("eve", 9), now, None), None);
    assert_eq!(
        record(&Action::Nothing, &envelope("eve", 9), now, Some("N")),
        None
    );
    assert_eq!(notice().kind, Kind::Notice);
    assert_eq!(notice().content, MONITOR_ENDED);
}

type Notes = Arc<Mutex<Vec<String>>>;

struct Running {
    feed: Sender<Feed>,
    typed: Receiver<Feed>,
    stop: Arc<AtomicBool>,
    handle: JoinHandle<End>,
    notes: Notes,
    dir: PathBuf,
}

fn run(name: &str, wait: Duration, early: Vec<Feed>) -> Running {
    let dir = temp(name);
    let writer = Writer::create(&dir).unwrap();
    let (feed, rx) = mpsc::channel();
    let notes: Notes = Arc::default();
    let sink = Arc::clone(&notes);
    let note = Box::new(move |line: &str| sink.lock().unwrap().push(line.to_string()));
    let stop = Arc::new(AtomicBool::new(false));
    let options = Options {
        nudge: Some("NUDGE".into()),
        wait,
    };
    let (typed, handle) = start(writer, rx, early, options, note, Arc::clone(&stop));
    Running {
        feed,
        typed,
        stop,
        handle,
        notes,
        dir,
    }
}

impl Running {
    fn end(self) -> (End, Vec<String>) {
        self.stop.store(true, Ordering::SeqCst);
        let end = self.handle.join().unwrap();
        let _ = std::fs::remove_dir_all(&self.dir);
        (end, self.notes.lock().unwrap().clone())
    }
}

fn event(action: Action, from: &str, seq: u64) -> Feed {
    Feed::Event(action, envelope(from, seq))
}

#[test]
fn with_a_ready_server_nothing_goes_to_the_typed_delivery() {
    let now = jiff::Timestamp::now().as_second();
    let early = vec![event(direct("one", now), "boss", 1)];
    let running = run("route-live", Duration::from_millis(400), early);
    handoff::mark_ready(&running.dir, now).unwrap();
    running.feed.send(event(Action::Nudge, "eve", 2)).unwrap();
    running.feed.send(Feed::Ended("refused".into())).unwrap();
    std::thread::sleep(Duration::from_millis(900));
    // The server read the first two lines.
    let lines = handoff::read(&running.dir, 0).unwrap();
    assert_eq!(lines.len(), 3);
    handoff::set_cursor(&running.dir, lines[1].end).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(running.typed.try_recv().is_err());
    let (end, notes) = running.end();
    assert_eq!(end.unread, 1, "the notice was not read");
    assert_eq!(end.monitor_ended.as_deref(), Some("refused"));
    assert!(!end.typed);
    assert_eq!(notes, ["coor wrap: the channel server is ready"]);
}

#[test]
fn with_no_server_the_waiting_lines_go_to_the_typed_delivery_in_order() {
    let now = jiff::Timestamp::now().as_second();
    let early = vec![event(direct("one", now), "boss", 1)];
    let running = run("route-none", Duration::from_millis(300), early);
    running.feed.send(event(Action::Nudge, "eve", 2)).unwrap();
    let first = running.typed.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(first, Feed::Action(direct("one", now)));
    let second = running.typed.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(second, Feed::Action(Action::Nudge));
    assert!(handoff::closed(&running.dir));
    // Each later line goes to the typed delivery at once.
    running
        .feed
        .send(event(direct("two", now), "boss", 3))
        .unwrap();
    running.feed.send(Feed::Ended("refused".into())).unwrap();
    let third = running.typed.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(third, Feed::Action(direct("two", now)));
    let fourth = running.typed.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(fourth, Feed::Ended("refused".into()));
    let lines = handoff::read(&running.dir, 0).unwrap().len();
    let (end, notes) = running.end();
    assert_eq!(lines, 2, "no line goes to the hand-off after the change");
    assert!(end.typed);
    assert_eq!(end.unread, 0);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].starts_with("coor wrap: no channel server was ready within 0 s: typed"));
    assert!(
        notes[0].ends_with("2 waiting line(s) go to it"),
        "{notes:?}"
    );
}

#[test]
fn a_line_that_the_server_read_is_not_typed_after_the_change() {
    let now = jiff::Timestamp::now().as_second();
    let early = vec![
        event(direct("one", now), "boss", 1),
        event(direct("two", now), "boss", 2),
    ];
    let running = run("route-partial", Duration::from_millis(600), early);
    std::thread::sleep(Duration::from_millis(150));
    let lines = handoff::read(&running.dir, 0).unwrap();
    // A server read the first line and stopped (its ready mark is old).
    handoff::set_cursor(&running.dir, lines[0].end).unwrap();
    handoff::mark_ready(&running.dir, now - 60).unwrap();
    let typed = running.typed.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(typed, Feed::Action(direct("two", now)));
    assert!(running
        .typed
        .recv_timeout(Duration::from_millis(300))
        .is_err());
    let (end, _) = running.end();
    assert!(end.typed);
}

#[test]
fn a_server_that_stops_gets_the_wait_again() {
    let now = jiff::Timestamp::now().as_second();
    let running = run("route-stop", Duration::from_secs(30), Vec::new());
    handoff::mark_ready(&running.dir, now).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    handoff::unmark_ready(&running.dir);
    std::thread::sleep(Duration::from_millis(300));
    let (end, notes) = running.end();
    assert!(!end.typed);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert_eq!(
        notes[1],
        "coor wrap: the channel server stopped; coor waits 30 s for a new start"
    );
}
