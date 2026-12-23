//! Tests of a line whose holds or inbox write fails (NeoTech/agent-swarm#576, review 3 of PR #580): it stays on the disk, it is handled one time, and no newer line comes before it.

use std::time::Duration;

use super::super::holds::Holds;
use super::limit_tests::{harness, keep_a_hold, line, line_seq, set_mode, Harness, ME};
use super::pending::PENDING_FILE;
use super::NEW_INBOX;

fn inbox(h: &Harness) -> String {
    std::fs::read_to_string(h.agent.layout.inbox().join(NEW_INBOX)).unwrap_or_default()
}

/// A directory with the name of the temporary file makes the holds write fail.
fn block_holds(h: &Harness) -> std::path::PathBuf {
    let block = h.agent.holds_file().with_extension("json.tmp");
    std::fs::create_dir(&block).unwrap();
    block
}

#[test]
fn a_direct_order_at_the_limit_is_kept_when_its_inbox_write_fails() {
    let (mut h, tx) = harness("order-fails");
    let dir = h.agent.layout.inbox();
    set_mode(&dir, 0o500);
    tx.send(line(ME, "ORDER review #5")).unwrap();
    h.agent
        .settle_bounded(Duration::from_millis(250), Duration::ZERO);
    let stopped = h.agent.pause_reason().is_some();
    set_mode(&dir, 0o700);
    assert!(stopped, "the session must not start without the order");

    h.agent.pump();
    assert_eq!(inbox(&h).matches("ORDER review #5").count(), 1);
    assert!(!h.agent.layout.root.join(PENDING_FILE).exists());
    assert!(h.agent.pause_reason().is_none());
}

#[test]
fn a_line_of_a_pump_whose_write_fails_comes_before_a_newer_line() {
    let (mut h, tx) = harness("pump-fails");
    let dir = h.agent.layout.inbox();
    set_mode(&dir, 0o500);
    tx.send(line_seq(1, ME, "ORDER first")).unwrap();
    h.agent.pump();
    tx.send(line_seq(2, ME, "ORDER second")).unwrap();
    h.agent.pump();
    set_mode(&dir, 0o700);

    h.agent.pump();
    let text = inbox(&h);
    let first: Vec<bool> = text.lines().map(|l| l.contains("ORDER first")).collect();
    assert_eq!(first, [true, false], "{text}");
}

#[test]
fn a_kept_hold_whose_holds_write_fails_is_one_time_in_the_inbox() {
    let (mut h, tx) = harness("kept-holds-fail");
    keep_a_hold(&mut h, &tx);
    let block = block_holds(&h);
    h.agent.pump();
    std::fs::remove_dir(&block).unwrap();
    h.agent.pump();
    assert_eq!(inbox(&h).lines().count(), 1, "{}", inbox(&h));
}

#[test]
fn a_new_hold_whose_holds_write_fails_is_one_time_in_the_inbox() {
    let (mut h, tx) = harness("new-holds-fail");
    let block = block_holds(&h);
    tx.send(line("all", "HOLD #123")).unwrap();
    h.agent.pump();
    std::fs::remove_dir(&block).unwrap();
    h.agent.pump();
    assert_eq!(inbox(&h).lines().count(), 1, "{}", inbox(&h));
    assert_eq!(h.agent.holds.list.len(), 1);
    assert_eq!(Holds::read(&h.agent.holds_file()).unwrap().list.len(), 1);
}

/// The GO ended the hold in memory, but not on the disk. A restart must not
/// bring the hold back.
#[test]
fn a_go_whose_holds_write_fails_is_on_the_disk_after_the_retry() {
    let (mut h, tx) = harness("go-fails");
    tx.send(line_seq(1, "all", "HOLD all")).unwrap();
    h.agent.pump();
    let file = h.agent.holds_file();
    assert_eq!(Holds::read(&file).unwrap().list.len(), 1);

    let block = block_holds(&h);
    tx.send(line_seq(2, "all", "GO")).unwrap();
    h.agent.pump();
    std::fs::remove_dir(&block).unwrap();
    h.agent.pump();
    assert!(Holds::read(&file).unwrap().list.is_empty());
    assert!(h.agent.pause_reason().is_none());
}
