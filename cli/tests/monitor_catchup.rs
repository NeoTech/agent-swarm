//! `coor monitor` with a cursor far behind the stream backlog limit: catch-up with replay pages, then the live stream (NeoTech/agent-swarm#318; docs/protocol.md, section 5).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::Read as _;

use std::sync::atomic::Ordering;

use common::run::{coor, coor_command, seqs_of};
use common::tied::Started;
use common::{wait_for, Broker};

const CURSOR: &str = "cursor-neotech.camcraft";
/// A backlog limit of the mock stream. The real broker has 1000
/// (worker/src/protocol.ts); a smaller one keeps the test fast, as each
/// cursor write is synced to the disk.
const MAX_BACKLOG: u64 = 100;

fn cursor_of(home: &std::path::Path) -> Option<u64> {
    std::fs::read_to_string(home.join(CURSOR))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// A long log: most messages to all, some to this agent, some to a
/// different agent (the cursor passes them, the monitor does not print them).
fn fill(broker: &Broker, count: u64) {
    for n in 1..=count {
        let to = match n % 10 {
            3 => "m5-worker-2",
            7 => "someone-else",
            _ => "all",
        };
        broker.push("m5-coordinator", to, &format!("message {n}"));
    }
}

/// Start a monitor, wait until its cursor reaches `head`, send one live
/// message, wait for it, then stop the monitor. Gives stdout and stderr.
fn run_until_live(
    broker: &Broker,
    home: &std::path::Path,
    args: &[&str],
    head: u64,
) -> (String, String) {
    let mut child = Started::from(coor_command(home, args).spawn().unwrap());
    // Read the pipes while the monitor runs: a full pipe blocks its writes.
    let drain = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            pipe.unwrap().read_to_string(&mut text).unwrap();
            text
        })
    };
    let stdout = drain(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = drain(child.stderr.take().map(|p| Box::new(p) as _));
    let start = std::time::Instant::now();
    let mut stopped = false;
    while !stopped && cursor_of(home) != Some(head) {
        assert!(
            start.elapsed().as_secs() < 60,
            "timeout: catch-up to the head {head} (cursor {:?})",
            cursor_of(home)
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
        stopped = child.try_wait().unwrap().is_some();
    }
    if stopped && cursor_of(home) != Some(head) {
        panic!(
            "the monitor stopped before the head {head} (cursor {:?}): {}",
            cursor_of(home),
            stderr.join().unwrap()
        );
    }
    wait_for("a new subscribe after the catch-up", || {
        broker.subscribes().last() == Some(&head)
    });
    let live = broker.push("m5-coordinator", "all", "a live message");
    wait_for("the live message", || cursor_of(home) == Some(live));
    child.kill().unwrap();
    child.wait().unwrap();
    (stdout.join().unwrap(), stderr.join().unwrap())
}

fn expected(from: u64, to: u64) -> Vec<u64> {
    (from..=to).filter(|n| n % 10 != 7).collect()
}

#[test]
fn a_cursor_far_behind_the_backlog_limit_catches_up_and_gets_new_messages() {
    let broker = Broker::start();
    broker
        .state
        .max_backlog
        .store(MAX_BACKLOG, Ordering::SeqCst);
    let head = 600; // two replay pages of at most 500
    fill(&broker, head);
    let home = broker.home("m5-worker-2");
    std::fs::write(home.join(CURSOR), "5\n").unwrap();
    let (stdout, stderr) = run_until_live(&broker, &home, &["monitor"], head);
    let mut want = expected(6, head);
    want.push(head + 1);
    // Each message once, in order: no loss and no repeat.
    assert_eq!(seqs_of(&stdout), want, "{stderr}");
    let subscribes = broker.subscribes();
    assert_eq!(subscribes.first(), Some(&5));
    assert_eq!(subscribes.last(), Some(&head));
    // The catch-up is visible: one line names the range.
    assert!(
        stderr.contains(&format!("reads the messages 6 to {head} with replay pages")),
        "{stderr}"
    );
    assert!(!stderr.contains("HTTP 413"), "{stderr}");
    // Bounded pages: no replay asks for more than the broker serves.
    for line in broker.state.request_lines.lock().unwrap().iter() {
        if let Some(limit) = line.split("limit=").nth(1) {
            let n: u64 = limit
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap()
                .parse()
                .unwrap();
            assert!((1..=500).contains(&n), "{line}");
        }
    }
}

#[test]
fn from_zero_on_a_long_log_with_deleted_messages_reports_the_gap_and_continues() {
    let broker = Broker::start();
    broker
        .state
        .max_backlog
        .store(MAX_BACKLOG, Ordering::SeqCst);
    let head = 700;
    fill(&broker, head);
    broker.state.first_kept.store(300, Ordering::SeqCst);
    let home = broker.home("m5-worker-2");
    let (stdout, stderr) = run_until_live(&broker, &home, &["monitor", "--from", "0"], head);
    let mut want = expected(300, head);
    want.push(head + 1);
    assert_eq!(seqs_of(&stdout), want, "{stderr}");
    // A skip is never silent: the deleted range is in one line.
    assert!(
        stderr.contains("the broker deleted the messages 1 to 299 before this monitor read them"),
        "{stderr}"
    );
}

#[test]
fn a_catch_up_that_cannot_move_the_cursor_stops_with_the_recovery_hint() {
    let broker = Broker::start();
    // The stream refuses each subscribe, but the replay has nothing to read:
    // the monitor must not loop on the refusal.
    for _ in 0..3 {
        broker.state.raw_frames.lock().unwrap().push(
            r#"{"op":"error","error":{"code":"too_large","message":"the backlog is too large"}}"#
                .into(),
        );
    }
    let home = broker.home("m5-worker-2");
    let run = coor(&home, &["monitor", "--from", "0"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(run.stderr.contains("HTTP 413 too_large"), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("the catch-up with replay pages did not move the cursor"),
        "{}",
        run.stderr
    );
    assert_eq!(broker.subscribes().len(), 1, "one subscribe, no loop");
}

#[test]
fn max_backlog_refuses_a_long_replay_and_keeps_the_cursor() {
    // #516: a reader that must never replay a long history by accident.
    let broker = Broker::start();
    fill(&broker, 300);
    let home = broker.home("m5-worker-2");
    std::fs::write(home.join(CURSOR), "5\n").unwrap();
    let run = coor(&home, &["monitor", "--max-backlog", "100"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(
        run.stderr.contains(
            "295 messages wait after the position 5 (to 300), more than --max-backlog 100"
        ),
        "{}",
        run.stderr
    );
    assert!(run.stdout.is_empty(), "{}", run.stdout);
    assert_eq!(cursor_of(&home), Some(5), "the cursor does not move");
    assert!(broker.subscribes().is_empty(), "no subscribe");
    // `--from 0` is an explicit whole-log replay; the guard still counts it.
    let run = coor(&home, &["monitor", "--from", "0", "--max-backlog", "299"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(broker.subscribes().is_empty(), "no subscribe");
    // #518 review: the refused `--from` does not move the old cursor.
    assert_eq!(cursor_of(&home), Some(5), "--from 0 refused: cursor stays");
}

#[test]
fn max_backlog_with_from_checks_once_so_a_growing_log_cannot_move_the_cursor_and_refuse() {
    // #518 review: the log grows from 300 to 301 between the two replay
    // answers of one start. The start checks once, before it commits `--from`.
    let broker = Broker::start();
    fill(&broker, 300);
    let home = broker.home("m5-worker-2");
    std::fs::write(home.join(CURSOR), "5\n").unwrap();
    broker.state.grow_after_replay.store(1, Ordering::SeqCst);
    let run = coor(
        &home,
        &["monitor", "--from", "0", "--max-backlog", "300", "--once"],
    );
    // Either the start passes (check saw 300) or it refuses with the old
    // cursor kept; it never refuses with the cursor at 0.
    if run.code == Some(2) {
        assert_eq!(cursor_of(&home), Some(5), "{}", run.stderr);
    } else {
        assert_eq!(run.code, Some(0), "{}", run.stderr);
    }
    assert_eq!(
        broker
            .state
            .request_lines
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.contains("/messages?after=0&limit=1"))
            .count(),
        1,
        "one backlog check for --from"
    );
}

#[test]
fn max_backlog_permits_a_replay_inside_the_limit() {
    let broker = Broker::start();
    let head = 300;
    fill(&broker, head);
    let home = broker.home("m5-worker-2");
    std::fs::write(home.join(CURSOR), "250\n").unwrap();
    // 50 messages wait: the limit permits them, and the stream replays them.
    let run = coor(&home, &["monitor", "--max-backlog", "50", "--once"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(seqs_of(&run.stdout), vec![251], "{}", run.stderr);
    assert_eq!(broker.subscribes().first(), Some(&250));
}

#[test]
fn max_backlog_needs_a_whole_number() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    for bad in ["-1", "x", "1.5"] {
        let run = coor(&home, &["monitor", "--max-backlog", bad]);
        assert_eq!(run.code, Some(2), "{bad}: {}", run.stderr);
        assert!(
            run.stderr.contains("--max-backlog needs a whole number"),
            "{}",
            run.stderr
        );
    }
}
