//! Tests of `Drain::settle_for` (NeoTech/agent-swarm#561): the drain before the last pause check of a round takes a line that comes some time after the line before it, and a stream with no pause does not keep it.

use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use super::{Drain, Event, SETTLE, SETTLE_MAX};

struct Count {
    rx: Receiver<Event>,
    taken: usize,
    /// The time that one event needs, as a slow lease lookup.
    work: Duration,
    /// The number of events before old holds ended.
    ended_after: Option<usize>,
}

impl Drain for Count {
    fn events(&self) -> &Receiver<Event> {
        &self.rx
    }
    fn handle(&mut self, _event: Event) {
        self.taken += 1;
        std::thread::sleep(self.work);
    }
    fn beat(&self) {}
    fn end_old_holds(&mut self) {
        self.ended_after = Some(self.taken);
    }
}

/// A sender as the monitor is: it takes `gap` between two lines (the cursor
/// write), and it waits until the loop took each line.
fn slow(lines: usize, gap: Duration) -> Count {
    let (tx, rx) = mpsc::sync_channel(0);
    std::thread::spawn(move || {
        for n in 0..lines {
            if tx.send(Event::Line(format!("line {n}"))).is_err() {
                return;
            }
            std::thread::sleep(gap);
        }
        // Keep the channel open: the monitor runs on after its last line.
        std::thread::sleep(Duration::from_secs(10));
    });
    Count {
        rx,
        taken: 0,
        work: Duration::ZERO,
        ended_after: None,
    }
}

#[test]
fn the_quiet_drain_takes_a_line_that_comes_after_a_slow_cursor_write() {
    let mut count = slow(4, Duration::from_millis(50));
    count.settle_for(SETTLE, SETTLE_MAX);
    assert_eq!(count.taken, 4);
    assert_eq!(count.ended_after, Some(4));
}

#[test]
fn a_stream_with_no_pause_ends_the_quiet_drain_at_its_limit() {
    let mut count = slow(usize::MAX, Duration::from_millis(5));
    let start = Instant::now();
    count.settle_for(SETTLE, Duration::from_millis(300));
    assert!(count.taken > 0);
    assert!(start.elapsed() < Duration::from_secs(5));
}

/// Review of PR 565: the limit is for the whole drain. An event that waits at
/// the limit is not taken, also when each event needs a slow call.
#[test]
fn no_event_is_taken_after_the_limit() {
    let mut count = slow(20, Duration::ZERO);
    count.work = Duration::from_millis(200);
    count.settle_for(SETTLE, Duration::from_millis(300));
    // At 0 ms and 200 ms; the limit comes during the second event.
    assert!((1..=2).contains(&count.taken), "{}", count.taken);
    assert_eq!(count.ended_after, Some(count.taken));
}
