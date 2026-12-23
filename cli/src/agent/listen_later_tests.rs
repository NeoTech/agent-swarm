//! Tests of the newer lines while a kept line waits (NeoTech/agent-swarm#576, review 8 of PR #580): the loop keeps taking events, so the monitor thread does not stop, and the order of the lines stays right.

use super::super::holds::Holds;
use super::limit_tests::{harness, line_seq, open, set_mode, ME};
use super::pending::{LATER_MAX, PENDING_FILE};
use super::{Event, NEW_INBOX};

/// The seq of each inbox line, in file order.
fn inbox_seqs(h: &super::limit_tests::Harness) -> Vec<u64> {
    let text = std::fs::read_to_string(h.agent.layout.inbox().join(NEW_INBOX)).unwrap_or_default();
    text.lines()
        .map(|l| {
            serde_json::from_str::<serde_json::Value>(l).unwrap()["seq"]
                .as_u64()
                .unwrap()
        })
        .collect()
}

/// The inbox write of the first order fails, so it waits. The monitor then
/// sends more lines than the channel holds. Before the fix, the loop took no
/// event, the send of the monitor thread did not return, and its heartbeat
/// (the lease renewal) stopped.
#[test]
fn newer_lines_are_taken_while_a_line_waits_and_keep_their_order() {
    let (mut h, tx) = harness("later-order");
    let dir = h.agent.layout.inbox();
    set_mode(&dir, 0o500);
    tx.send(line_seq(1, ME, "ORDER first")).unwrap();
    h.agent.pump();
    assert!(h.agent.kept.stuck);

    let monitor = std::thread::spawn(move || {
        for seq in 2..=20 {
            if tx.send(line_seq(seq, ME, &format!("ORDER {seq}"))).is_err() {
                return;
            }
        }
        // The thread comes back to its loop: a heartbeat can go out.
        let _ = tx.send(Event::Note("heartbeat".into()));
    });
    for _ in 0..400 {
        if monitor.is_finished() {
            break;
        }
        h.agent.pump();
    }
    let free = monitor.is_finished();
    assert!(
        h.agent.pause_reason().is_some(),
        "no session while a line waits"
    );
    set_mode(&dir, 0o700);
    assert!(free, "the monitor thread is stopped in its send");
    assert_eq!(h.agent.kept.later.len(), 19);

    h.agent.pump();
    assert_eq!(inbox_seqs(&h), (1..=20).collect::<Vec<u64>>());
    assert!(!h.agent.kept.stuck);
    assert!(h.agent.kept.later.is_empty());
    assert!(!h.agent.layout.root.join(PENDING_FILE).exists());
    assert!(h.agent.pause_reason().is_none());
}

/// A newer line whose write fails too stops the handling of the list: it
/// and each line after it stay, in order.
#[test]
fn a_newer_line_that_fails_keeps_itself_and_each_line_after_it() {
    let (mut h, tx) = harness("later-fails");
    let dir = h.agent.layout.inbox();
    set_mode(&dir, 0o500);
    tx.send(line_seq(1, ME, "ORDER first")).unwrap();
    h.agent.pump();
    tx.send(line_seq(2, ME, "ORDER second")).unwrap();
    h.agent.pump();
    tx.send(line_seq(3, ME, "ORDER third")).unwrap();
    h.agent.pump();
    assert_eq!(h.agent.kept.later.len(), 2);
    set_mode(&dir, 0o700);

    h.agent.pump();
    assert_eq!(inbox_seqs(&h), [1, 2, 3]);
}

/// The list has a limit. A line after it is not kept, and the log says so
/// with its seq: no silent loss.
#[test]
fn a_line_after_the_limit_of_the_list_is_named_in_the_log() {
    let (mut h, _tx) = harness("later-limit");
    h.agent.kept.stuck = true;
    for seq in 1..=(LATER_MAX as u64 + 1) {
        let Event::Line(text) = line_seq(seq, ME, "ORDER n") else {
            unreachable!()
        };
        h.agent.keep_later(text);
    }
    assert_eq!(h.agent.kept.later.len(), LATER_MAX);
    let log =
        std::fs::read_to_string(h.agent.layout.root.join(super::super::record::LOG_FILE)).unwrap();
    let lost = format!("monitor: LOST seq {}", LATER_MAX + 1);
    assert!(log.contains(&lost), "{log}");
}

/// The ruling at f0fbc47c of PR #580, item 1: a FREEZE after a full list is
/// kept. Before the fix, it was dropped, and the loop ran when the write
/// fault ended.
#[test]
fn a_freeze_after_a_full_list_is_kept_and_stops_the_loop() {
    let (mut h, tx) = harness("later-full-freeze");
    let dir = h.agent.layout.inbox();
    set_mode(&dir, 0o500);
    tx.send(line_seq(1, ME, "ORDER first")).unwrap();
    h.agent.pump();
    assert!(h.agent.kept.stuck);
    for seq in 2..=(LATER_MAX as u64 + 1) {
        let Event::Line(text) = line_seq(seq, "all", "note") else {
            unreachable!()
        };
        h.agent.keep_later(text);
    }
    tx.send(line_seq(LATER_MAX as u64 + 2, ME, "FREEZE"))
        .unwrap();
    h.agent.pump();
    set_mode(&dir, 0o700);
    assert_eq!(h.agent.kept.later.len(), LATER_MAX + 1);

    h.agent.pump();
    assert!(!h.agent.kept.stuck);
    assert!(
        h.agent.pause_reason().is_some(),
        "the FREEZE must stop the loop"
    );
}

/// The ruling at f0fbc47c of PR #580, item 3: the holds write of an
/// UNFREEZE in the list fails. The retry writes the holds file, so a
/// restart does not bring the FREEZE back.
#[test]
fn an_unfreeze_in_the_list_whose_holds_write_fails_is_on_the_disk_after_the_retry() {
    let (mut h, tx) = harness("later-unfreeze");
    tx.send(line_seq(1, ME, "FREEZE")).unwrap();
    h.agent.pump();
    let file = h.agent.holds_file();
    assert_eq!(Holds::read(&file).unwrap().list.len(), 1);

    h.agent.kept.stuck = true;
    let Event::Line(text) = line_seq(2, ME, "UNFREEZE") else {
        unreachable!()
    };
    h.agent.keep_later(text);
    let block = file.with_extension("json.tmp");
    std::fs::create_dir(&block).unwrap();
    h.agent.pump();
    assert!(h.agent.kept.stuck);
    std::fs::remove_dir(&block).unwrap();
    h.agent.pump();
    assert!(!h.agent.kept.stuck);
    assert!(Holds::read(&file).unwrap().list.is_empty());
    let (again, _tx) = open(&h.root);
    assert!(
        again.pause_reason().is_none(),
        "a restart brings the FREEZE back"
    );
}
