//! `coor monitor` with a cursor far behind the stream backlog limit: catch-up with replay pages, then the live stream (NeoTech/agent-swarm#318; docs/protocol.md, section 5).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::atomic::Ordering;

use common::run::{coor, coor_command, seqs_of};
use common::{wait_for, Broker};

const CURSOR: &str = "cursor-neotech.camcraft";
/// The backlog limit of the real broker (worker/src/protocol.ts).
const MAX_BACKLOG: u64 = 1000;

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
    let mut child = coor_command(home, args).spawn().unwrap();
    let start = std::time::Instant::now();
    let mut stopped = false;
    while !stopped && cursor_of(home) != Some(head) {
        assert!(
            start.elapsed().as_secs() < 15,
            "timeout: catch-up to the head"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
        stopped = child.try_wait().unwrap().is_some();
    }
    if stopped && cursor_of(home) != Some(head) {
        let out = child.wait_with_output().unwrap();
        panic!(
            "the monitor stopped before the head {head} (cursor {:?}): {}",
            cursor_of(home),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    wait_for("a new subscribe after the catch-up", || {
        broker.subscribes().last() == Some(&head)
    });
    let live = broker.push("m5-coordinator", "all", "a live message");
    wait_for("the live message", || cursor_of(home) == Some(live));
    child.kill().unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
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
    let head = 2 * MAX_BACKLOG + 345;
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
    let head = MAX_BACKLOG + 600;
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
