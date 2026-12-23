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

/// Keep a direct ORDER at the limit: its inbox write fails.
fn keep_an_order(h: &mut Harness, tx: &std::sync::mpsc::SyncSender<super::Event>) {
    let dir = h.agent.layout.inbox();
    set_mode(&dir, 0o500);
    tx.send(line(ME, "ORDER review #5")).unwrap();
    h.agent
        .settle_bounded(Duration::from_millis(250), Duration::ZERO);
    set_mode(&dir, 0o700);
    assert!(h.agent.layout.root.join(PENDING_FILE).exists());
}

/// Review 4 of PR #580, finding 1: the update of the pending file fails
/// after its order went to the inbox. Each retry must not add it again.
#[test]
fn a_kept_order_whose_file_update_fails_is_one_time_in_the_inbox() {
    let (mut h, tx) = harness("update-fails");
    keep_an_order(&mut h, &tx);
    super::pending::FAIL_UPDATE.with(|f| f.set(true));
    h.agent.pump();
    h.agent.pump();
    assert!(h.agent.kept.stuck, "the file is not updated");
    super::pending::FAIL_UPDATE.with(|f| f.set(false));
    h.agent.pump();
    assert!(!h.agent.kept.stuck);
    assert!(!h.agent.layout.root.join(PENDING_FILE).exists());
    assert_eq!(
        inbox(&h).matches("ORDER review #5").count(),
        1,
        "{}",
        inbox(&h)
    );
}

/// Review 5 of PR #580, finding 1: only a part of the order fits in the
/// inbox file. The retry must not add the whole order after that part.
#[test]
fn a_kept_order_whose_inbox_write_stops_in_the_middle_is_one_whole_line() {
    let (mut h, tx) = harness("part-write");
    super::pending::PART_WRITE.with(|p| p.set(Some(10)));
    tx.send(line(ME, "ORDER review #5")).unwrap();
    h.agent
        .settle_bounded(Duration::from_millis(250), Duration::ZERO);
    assert!(h.agent.layout.root.join(PENDING_FILE).exists());
    assert_eq!(inbox(&h), "", "the part of the line stays");

    h.agent.pump();
    let text = inbox(&h);
    assert_eq!(text.lines().count(), 1, "{text}");
    for record in text.lines() {
        serde_json::from_str::<serde_json::Value>(record).expect(record);
    }
    assert!(text.contains("ORDER review #5"), "{text}");
    assert!(!h.agent.layout.root.join(PENDING_FILE).exists());
}

/// Review 4 of PR #580, finding 2: the monitor did not keep its cursor past
/// the kept order, so after a restart it sends the same seq again.
#[test]
fn a_kept_order_that_the_monitor_sends_again_is_one_time_in_the_inbox() {
    let (mut h, tx) = harness("replay");
    keep_an_order(&mut h, &tx);
    drop(tx);

    let (mut again, tx) = super::limit_tests::open(&h.root);
    tx.send(line(ME, "ORDER review #5")).unwrap();
    again.pump();
    assert!(again.events.try_recv().is_err(), "the replay was taken");
    let text = std::fs::read_to_string(again.layout.inbox().join(NEW_INBOX)).unwrap();
    assert_eq!(text.matches("ORDER review #5").count(), 1, "{text}");
}

/// Review 6 of PR #580: a full or read-only disk makes the inbox write and
/// the write of the pending file fail together. The order stays in memory,
/// the loop takes no newer line, and the next pump writes it first.
#[test]
fn an_order_whose_inbox_and_pending_writes_fail_is_not_lost() {
    let (mut h, tx) = harness("both-fail");
    let dir = h.agent.layout.inbox();
    let root = h.agent.layout.root.clone();
    let block = root.join(PENDING_FILE).with_extension("jsonl.new");
    std::fs::create_dir(&block).unwrap();
    set_mode(&dir, 0o500);
    tx.send(line_seq(1, ME, "ORDER first")).unwrap();
    h.agent.pump();
    let stopped = h.agent.pause_reason().is_some();
    set_mode(&dir, 0o700);
    std::fs::remove_dir(&block).unwrap();
    assert!(stopped, "the session must not start without the order");

    tx.send(line_seq(2, ME, "ORDER second")).unwrap();
    h.agent.pump();
    h.agent.pump();
    let text = inbox(&h);
    let first: Vec<bool> = text.lines().map(|l| l.contains("ORDER first")).collect();
    assert_eq!(first, [true, false], "{text}");
    assert!(h.agent.pause_reason().is_none());
}

/// Review 7 of PR #580, finding 2: a kept order went to the inbox, then the
/// update of the pending file failed, then the process restarted. The new
/// process handles the kept line again; the inbox must not take it again.
#[test]
fn a_kept_order_handled_before_a_restart_is_one_time_in_the_inbox() {
    let (mut h, tx) = harness("restart-update-fails");
    keep_an_order(&mut h, &tx);
    super::pending::FAIL_UPDATE.with(|f| f.set(true));
    h.agent.pump();
    super::pending::FAIL_UPDATE.with(|f| f.set(false));
    assert_eq!(inbox(&h).matches("ORDER review #5").count(), 1);
    drop(tx);

    let (mut again, _tx) = super::limit_tests::open(&h.root);
    again.pump();
    assert!(!again.layout.root.join(PENDING_FILE).exists());
    let text = inbox(&h);
    assert_eq!(text.matches("ORDER review #5").count(), 1, "{text}");
}

/// Review 7 of PR #580, finding 3: an UNFREEZE whose holds write and pending
/// write both fail waits in memory. Its retry finds no FREEZE in the table,
/// but the FREEZE is still on the disk: the retry must write the table, so
/// a restart does not bring the FREEZE back.
#[test]
fn an_unfreeze_kept_in_memory_ends_the_freeze_on_the_disk() {
    let (mut h, tx) = harness("unfreeze-in-memory");
    tx.send(line_seq(1, "all", "FREEZE")).unwrap();
    h.agent.pump();
    let file = h.agent.holds_file();
    assert_eq!(Holds::read(&file).unwrap().list.len(), 1);

    let holds_block = block_holds(&h);
    let pending_block = h
        .agent
        .layout
        .root
        .join(PENDING_FILE)
        .with_extension("jsonl.new");
    std::fs::create_dir(&pending_block).unwrap();
    tx.send(line_seq(2, "all", "UNFREEZE")).unwrap();
    h.agent.pump();
    assert_eq!(h.agent.kept.queued.len(), 1, "the line waits in memory");
    std::fs::remove_dir(&holds_block).unwrap();
    std::fs::remove_dir(&pending_block).unwrap();

    h.agent.pump();
    assert!(Holds::read(&file).unwrap().list.is_empty());
    assert!(h.agent.pause_reason().is_none());
}
