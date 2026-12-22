//! Tests of the channel delivery thread of `coor wrap` (route.rs, NeoTech/agent-swarm#480): the event of each action, no typed line while a server is ready, and the change to the typed delivery with each waiting line when no server starts.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Mutex;

use super::*;
use crate::preflight::{Level, Outcome};
use crate::wrap::channel::handoff::tests::temp;
use crate::wrap::classify::tests::stop_orders;
use crate::wrap::preflight::{FULL_NOTICE, REVIEW_ONLY_NOTICE};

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
    run_gated(name, wait, early, None)
}

fn run_gated(name: &str, wait: Duration, early: Vec<Feed>, gate: Option<Gate>) -> Running {
    let nudge = Some("NUDGE".into());
    run_options(name, Options { nudge, wait }, early, gate)
}

fn run_options(name: &str, options: Options, early: Vec<Feed>, gate: Option<Gate>) -> Running {
    let dir = temp(name);
    let writer = Writer::create(&dir).unwrap();
    let (feed, rx) = mpsc::channel();
    let notes: Notes = Arc::default();
    let sink = Arc::clone(&notes);
    let note = Box::new(move |line: &str| sink.lock().unwrap().push(line.to_string()));
    let stop = Arc::new(AtomicBool::new(false));
    let (typed, handle) = start_gated(writer, rx, early, options, note, Arc::clone(&stop), gate);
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

/// #541: a gated task that waits when the monitor ended still gets to the
/// typed delivery, before the end of the monitor.
#[test]
fn a_gated_task_goes_to_the_typed_delivery_before_the_end_of_the_monitor() {
    let now = jiff::Timestamp::now().as_second();
    let gate = Gate::new(Level::Full, Arc::new(|| Outcome::Ready(Level::Full)));
    let early = vec![
        event(direct("one", now), "boss", 1),
        Feed::Ended("refused".into()),
    ];
    let running = run_gated(
        "route-gated-end",
        Duration::from_millis(200),
        early,
        Some(gate),
    );
    let first = running.typed.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(first, event(direct("one", now), "boss", 1));
    let second = running.typed.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(second, Feed::Ended("refused".into()));
    let (end, _) = running.end();
    assert_eq!(end.monitor_ended.as_deref(), Some("refused"));
}

/// Read the hand-off until it has `count` records.
fn records(running: &Running, count: usize) -> Vec<Record> {
    let start = Instant::now();
    loop {
        let lines = handoff::read(&running.dir, 0).unwrap();
        if lines.len() >= count {
            return lines
                .iter()
                .map(|line| serde_json::from_slice(line.bytes.as_ref().unwrap()).unwrap())
                .collect();
        }
        assert!(start.elapsed() < Duration::from_secs(8), "{lines:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Triage of PR 557: a `WAIT` holds the task, and each stop order goes at once.
#[test]
fn each_stop_order_goes_while_the_gate_holds_the_tasks() {
    let now = jiff::Timestamp::now().as_second();
    let wait = || Outcome::wait("paused by operator", Some(600));
    let gate = Gate::new(Level::Full, Arc::new(wait));
    let early = vec![event(direct("a task", now), "boss", 1)];
    let limit = Duration::from_secs(30);
    let running = run_gated("route-stop-order", limit, early, Some(gate));
    handoff::mark_ready(&running.dir, now).unwrap();
    let table = stop_orders();
    for (seq, (_, action, _)) in (2..).zip(&table) {
        let mut action = action.clone();
        // The table has a fixed time: a direct message is recent here.
        if let Action::Stop(order) = &mut action {
            if let Action::Direct { sent, .. } = &mut **order {
                *sent = now;
            }
        }
        running.feed.send(event(action, "boss", seq)).unwrap();
    }
    let records = records(&running, table.len());
    for ((seq, (name, _, text)), record) in (2..).zip(&table).zip(&records) {
        let kind = if *text { Kind::Direct } else { Kind::Nudge };
        assert_eq!((record.seq, record.kind), (Some(seq), kind), "{name}");
    }
    let (end, _) = running.end();
    assert_eq!(end.unread, table.len() + 1, "the task still waits");
}

/// Triage of PR 557: `GO` waits for the gate, a newer `HOLD` goes, and then
/// the gate opens. `GO` comes as a nudge only.
#[test]
fn a_held_go_is_a_nudge_after_a_newer_hold() {
    let now = jiff::Timestamp::now().as_second();
    let open = Arc::new(AtomicBool::new(false));
    let ready = Arc::clone(&open);
    let check = move || match ready.load(Ordering::SeqCst) {
        true => Outcome::Ready(Level::Full),
        false => Outcome::wait("usage", Some(1)),
    };
    let gate = Gate::new(Level::Full, Arc::new(check));
    let early = vec![event(direct("GO", now), "boss", 1)];
    let limit = Duration::from_secs(30);
    let running = run_gated("route-stop-go", limit, early, Some(gate));
    handoff::mark_ready(&running.dir, now).unwrap();
    let hold = Action::Stop(Box::new(direct("HOLD", now)));
    running.feed.send(event(hold, "boss", 2)).unwrap();
    let newer = event(direct("newer task", now), "boss", 3);
    running.feed.send(newer).unwrap();
    records(&running, 1);
    open.store(true, Ordering::SeqCst);
    let seen: Vec<_> = records(&running, 3)
        .into_iter()
        .map(|record| (record.seq, record.kind, record.content))
        .collect();
    running.end();
    let want = [
        (Some(2), Kind::Direct, "HOLD".to_string()),
        (Some(1), Kind::Nudge, "NUDGE".to_string()),
        (Some(3), Kind::Direct, "newer task".to_string()),
    ];
    assert_eq!(seen, want);
}

/// Review of PR 557: with `nudge = false`, a nudge and a direct message that
/// is too old give no event, so they run no preflight check.
#[test]
fn a_task_with_no_event_runs_no_check() {
    let now = jiff::Timestamp::now().as_second();
    let checks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = Arc::clone(&checks);
    let gate = Gate::new(
        Level::Full,
        Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            Outcome::Ready(Level::Full)
        }),
    );
    let early = vec![
        event(Action::Nudge, "eve", 1),
        event(direct("old", now - 3600), "boss", 2),
        event(direct("one", now), "boss", 3),
    ];
    let wait = Duration::from_secs(30);
    let options = Options { nudge: None, wait };
    let running = run_options("route-no-nudge", options, early, Some(gate));
    handoff::mark_ready(&running.dir, now).unwrap();
    let start = Instant::now();
    while handoff::read(&running.dir, 0).unwrap().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(checks.load(Ordering::SeqCst), 1, "only for the direct task");
    running.end();
}

/// #541: a level goes as its own kind, not as the end of the monitor, and
/// before the task that its check permits.
#[test]
fn a_changed_level_is_a_preflight_event_before_its_task() {
    let now = jiff::Timestamp::now().as_second();
    let gate = Gate::new(Level::ReviewOnly, Arc::new(|| Outcome::Ready(Level::Full)));
    let early = vec![
        Feed::Notice(REVIEW_ONLY_NOTICE.into()),
        event(direct("one", now), "boss", 1),
    ];
    let running = run_gated("route-level", Duration::from_secs(30), early, Some(gate));
    handoff::mark_ready(&running.dir, now).unwrap();
    let start = Instant::now();
    let lines = loop {
        let lines = handoff::read(&running.dir, 0).unwrap();
        if lines.len() == 3 {
            break lines;
        }
        assert!(start.elapsed() < Duration::from_secs(8), "{lines:?}");
        std::thread::sleep(Duration::from_millis(20));
    };
    let records: Vec<Record> = lines
        .iter()
        .map(|line| serde_json::from_slice(line.bytes.as_ref().unwrap()).unwrap())
        .collect();
    let seen: Vec<_> = records
        .iter()
        .map(|r| (r.kind, r.content.as_str()))
        .collect();
    assert_eq!(
        seen,
        [
            (Kind::Preflight, REVIEW_ONLY_NOTICE),
            (Kind::Preflight, FULL_NOTICE),
            (Kind::Direct, "one"),
        ]
    );
    running.end();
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

#[path = "route_stop_tests.rs"]
mod stop_tests;
