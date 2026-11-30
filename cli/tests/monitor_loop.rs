//! The monitor loop against the local mock broker: a dropped connection, a gap, deleted messages, addresses, heartbeat and bad frames; rules from docs/protocol.md (sections 3, 5 and 8) and the Prime Directive of AGENTS.md.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::Write;
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use common::run::seqs_of;
use common::{free_addr, wait_for, Broker};
use coor::credentials;
use coor::error::CoorError;
use coor::monitor::{self, MonitorOptions, Timings};
use coor::settings::{self, Overrides};
use serde_json::json;

/// An output that the test can read while the monitor runs.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Shared {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Running {
    out: Shared,
    diag: Shared,
    done: mpsc::Receiver<Result<(), CoorError>>,
}

impl Running {
    fn result(&self) -> Result<(), CoorError> {
        self.done
            .recv_timeout(Duration::from_secs(15))
            .expect("the monitor did not stop in 15 seconds")
    }
}

fn fast() -> Timings {
    Timings {
        heartbeat: Duration::from_secs(60),
        backoff_min: Duration::from_millis(20),
        backoff_max: Duration::from_millis(80),
        connect: Duration::from_secs(5),
    }
}

/// Start the monitor of the library in a thread, with the settings folder
/// of the broker and an optional different Worker address.
fn start(home: &std::path::Path, url: Option<String>, options: MonitorOptions) -> Running {
    let flags = Overrides {
        home: Some(home.to_string_lossy().into_owned()),
        worker_url: url,
        ..Overrides::default()
    };
    let settings = settings::load(&flags, &|_| None).unwrap();
    let token = credentials::load(&settings.home).unwrap();
    let (out, diag) = (Shared::default(), Shared::default());
    let (mut out2, mut diag2) = (out.clone(), diag.clone());
    let (tx, done) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(monitor::run(
            &settings, &token, &options, &mut out2, &mut diag2,
        ));
    });
    Running { out, diag, done }
}

fn options(limit: u64) -> MonitorOptions {
    MonitorOptions {
        limit: Some(limit),
        timings: fast(),
        ..MonitorOptions::default()
    }
}

#[test]
fn a_dropped_connection_loses_no_message_and_repeats_none() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    let running = start(&home, None, options(5));
    wait_for("first subscribe", || broker.subscribes() == vec![0]);
    broker.push("a1", "all", "one");
    wait_for("line 1", || seqs_of(&running.out.text()) == vec![1]);
    broker.drop_streams();
    // These two arrive while the monitor has no connection.
    broker.push("a1", "all", "two");
    broker.push("a1", "all", "three");
    wait_for("second subscribe", || broker.subscribes().len() == 2);
    broker.push("a1", "all", "four");
    broker.push("a1", "all", "five");
    running.result().unwrap();
    assert_eq!(seqs_of(&running.out.text()), vec![1, 2, 3, 4, 5]);
    assert_eq!(
        broker.subscribes(),
        vec![0, 1],
        "the replay starts after the cursor"
    );
    let diag = running.diag.text();
    assert!(
        diag.starts_with("coor monitor: connection failed"),
        "{diag}"
    );
    assert!(diag.contains("the next attempt is in"), "{diag}");
    assert_eq!(diag.lines().count(), 1, "one line for one drop: {diag}");
    assert!(!diag.contains(broker.token()));
}

#[test]
fn the_monitor_waits_for_a_broker_that_is_down_and_then_reads() {
    let addr = free_addr();
    let seed = Broker::start();
    let home = seed.home("m5-worker-2");
    let running = start(&home, Some(format!("http://{addr}")), options(1));
    wait_for("two failed attempts", || {
        running.diag.text().lines().count() >= 2
    });
    assert!(
        running.diag.text().contains("connection failed"),
        "{}",
        running.diag.text()
    );
    assert_eq!(running.out.text(), "");
    let broker = Broker::start_at(addr, seed.token().to_string());
    wait_for("subscribe", || !broker.subscribes().is_empty());
    broker.push("a1", "all", "the broker is back");
    running.result().unwrap();
    assert_eq!(seqs_of(&running.out.text()), vec![1]);
}

#[test]
fn a_gap_in_the_stream_is_filled_by_a_replay() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    broker.state.hidden.lock().unwrap().extend([2, 3]);
    let running = start(&home, None, options(4));
    wait_for("subscribe", || !broker.subscribes().is_empty());
    for n in 1..=4 {
        broker.push("a1", "all", &format!("message {n}"));
    }
    running.result().unwrap();
    assert_eq!(
        seqs_of(&running.out.text()),
        vec![1, 2, 3, 4],
        "in order, none lost"
    );
    assert_eq!(running.diag.text(), "");
}

#[test]
fn deleted_messages_give_one_diagnostic_and_the_monitor_continues() {
    let broker = Broker::start();
    for n in 1..=3 {
        broker.push("a1", "all", &format!("message {n}"));
    }
    broker.state.hidden.lock().unwrap().extend([1, 2]);
    broker.state.first_kept.store(3, Ordering::SeqCst);
    let home = broker.home("m5-worker-2");
    let mut opts = options(1);
    opts.from = Some(0);
    let running = start(&home, None, opts);
    running.result().unwrap();
    assert_eq!(seqs_of(&running.out.text()), vec![3]);
    let diag = running.diag.text();
    assert!(diag.contains("deleted the messages 1 to 2"), "{diag}");
}

#[test]
fn only_messages_for_this_agent_are_printed_but_the_cursor_passes_all() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    let running = start(&home, None, options(3));
    wait_for("subscribe", || !broker.subscribes().is_empty());
    broker.push("a1", "m5-worker-3", "for a different agent");
    broker.push("a1", "group:scout", "for a different group");
    broker.push("m5-worker-2", "all", "my own message");
    broker.push("a1", "group:worker", "for my group");
    broker.push("a1", "m5-worker-2", "for me");
    broker.push("a1", "all", "for all");
    running.result().unwrap();
    assert_eq!(seqs_of(&running.out.text()), vec![4, 5, 6]);
    assert_eq!(
        std::fs::read_to_string(home.join("cursor-neotech.camcraft")).unwrap(),
        "6\n"
    );
    // --all prints each message.
    let mut opts = options(3);
    opts.all = true;
    opts.from = Some(0);
    let all = start(&home, None, opts);
    all.result().unwrap();
    assert_eq!(seqs_of(&all.out.text()), vec![1, 2, 3]);
}

#[test]
fn a_heartbeat_goes_out_at_each_interval() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    let mut opts = options(1);
    opts.timings.heartbeat = Duration::from_millis(40);
    let running = start(&home, None, opts);
    wait_for("three heartbeats", || {
        broker.state.heartbeats.load(Ordering::SeqCst) >= 3
    });
    assert_eq!(
        running.out.text(),
        "",
        "a heartbeat answer is not a message"
    );
    broker.push("a1", "all", "after the heartbeats");
    running.result().unwrap();
    assert_eq!(seqs_of(&running.out.text()), vec![1]);
    assert_eq!(broker.subscribes().len(), 1, "the connection stayed open");
    assert_eq!(running.diag.text(), "");
}

#[test]
fn bad_frames_and_bad_messages_give_diagnostics_and_do_not_stop_the_monitor() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    broker.state.raw_frames.lock().unwrap().extend([
        "this is not JSON".to_string(),
        "{\"seq\":\"7\"}".to_string(),
        "[1,2,3]".to_string(),
        "{\"op\":\"subscribed\"}".to_string(),
    ]);
    let running = start(&home, None, options(1));
    wait_for("subscribe", || !broker.subscribes().is_empty());
    // Bad broker data of version 1: no build of coor can read it.
    broker.push_raw(json!({"v":1,"ts":"t","channel":"NeoTech/Camcraft","from":"Bad Id","to":"all","kind":"msg","body":"x"}));
    broker.push_raw(
        json!({"v":1,"ts":"t","channel":"NeoTech/Camcraft","from":"a1","to":"all","kind":"msg"}),
    );
    broker.push("a1", "all", "a good message");
    running.result().unwrap();
    assert_eq!(seqs_of(&running.out.text()), vec![3]);
    let diag = running.diag.text();
    assert!(diag.contains("not JSON"), "{diag}");
    assert!(diag.contains("bad 'seq'"), "{diag}");
    assert!(diag.contains("refused the message 1"), "{diag}");
    assert!(diag.contains("refused the message 2"), "{diag}");
    assert_eq!(diag.lines().count(), 4, "{diag}");
}

/// A message that only a newer coor can read stops the monitor. The cursor
/// stays before it, so the message is not lost: the updated coor prints it.
#[test]
fn a_message_of_a_newer_protocol_stops_the_monitor_and_keeps_the_cursor() {
    let newer = [
        json!({"v":2,"ts":"t","channel":"NeoTech/Camcraft","from":"a1","to":"all","kind":"msg","body":"x"}),
        json!({"v":1,"ts":"t","channel":"NeoTech/Camcraft","from":"a1","to":"all","kind":"vote","body":"x"}),
    ];
    for (hide, message) in newer.into_iter().enumerate().map(|(n, m)| (n == 1, m)) {
        let broker = Broker::start();
        let home = broker.home("m5-worker-2");
        let cursor = home.join("cursor-neotech.camcraft");
        if hide {
            // The second run gets the message from a replay, not from the stream.
            broker.state.hidden.lock().unwrap().insert(2);
        }
        let running = start(&home, None, options(3));
        wait_for("subscribe", || !broker.subscribes().is_empty());
        broker.push("a1", "all", "before");
        broker.push_raw(message);
        broker.push("a1", "all", "after");
        let err = running.result().unwrap_err();
        assert!(matches!(err, CoorError::Version(_)), "{err:?}");
        assert!(!err.is_transient());
        assert_eq!(err.exit_code(), 1);
        let text = err.to_string();
        assert!(
            text.contains("cannot read the message 2") && text.contains("update coor"),
            "{text}"
        );
        assert_eq!(
            seqs_of(&running.out.text()),
            vec![1],
            "nothing after the message is printed"
        );
        assert_eq!(
            std::fs::read_to_string(&cursor).unwrap(),
            "1\n",
            "the cursor did not pass it"
        );
        // A restart of the same build stops at the same place. It skips nothing.
        let again = start(&home, None, options(1));
        assert!(matches!(again.result(), Err(CoorError::Version(_))));
        assert_eq!(again.out.text(), "");
        assert_eq!(std::fs::read_to_string(&cursor).unwrap(), "1\n");
        // The operator can pass the message by hand with --from.
        let mut opts = options(1);
        opts.from = Some(2);
        let passed = start(&home, None, opts);
        passed.result().unwrap();
        assert_eq!(seqs_of(&passed.out.text()), vec![3]);
    }
}

/// Two monitors on one settings folder: the second one is refused, so it
/// cannot move the cursor past a message that the first one did not print.
#[test]
fn a_second_monitor_on_the_same_folder_is_refused_and_loses_no_message() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    for n in 1..=10 {
        broker.push("a1", "all", &format!("message {n}"));
    }
    std::fs::write(home.join("cursor-neotech.camcraft"), "10\n").unwrap();
    let long = start(&home, None, options(2));
    wait_for("subscribe", || broker.subscribes() == vec![10]);
    for all in [false, true] {
        let mut opts = options(1);
        opts.all = all;
        let err = start(&home, None, opts).result().unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(
            err.to_string().contains("a different coor monitor"),
            "{err}"
        );
    }
    assert_eq!(
        broker.subscribes(),
        vec![10],
        "the second monitor made no request"
    );
    broker.push("a1", "all", "message 11");
    broker.push("a1", "all", "message 12");
    long.result().unwrap();
    assert_eq!(
        seqs_of(&long.out.text()),
        vec![11, 12],
        "the first monitor saw each message"
    );
    // The lock ends with the first monitor.
    broker.push("a1", "all", "message 13");
    let next = start(&home, None, options(1));
    next.result().unwrap();
    assert_eq!(seqs_of(&next.out.text()), vec![13]);
}

#[test]
fn an_error_frame_with_a_final_code_ends_the_monitor() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    broker.state.raw_frames.lock().unwrap().push(
        json!({"error": {"code": "unauthorized", "message": "the token was revoked"}}).to_string(),
    );
    let running = start(&home, None, options(1));
    let err = running.result().unwrap_err();
    assert!(
        matches!(err, CoorError::Refused { status: 401, .. }),
        "{err:?}"
    );
    assert_eq!(running.out.text(), "");
}

#[test]
fn an_incompatible_subscription_stops_before_delivery() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    broker
        .state
        .raw_frames
        .lock()
        .unwrap()
        .push(json!({"op": "subscribed", "protocol": 2}).to_string());
    let mut opts = options(1);
    opts.from = Some(0);
    broker.push("a1", "all", "do not deliver");
    let running = start(&home, None, opts);
    assert!(matches!(
        running.result().unwrap_err(),
        CoorError::Version(_)
    ));
    assert!(running.out.text().is_empty());
    assert_eq!(
        std::fs::read_to_string(home.join("cursor-neotech.camcraft")).unwrap(),
        "0\n"
    );
}
