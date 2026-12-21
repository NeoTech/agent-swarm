//! Tests of `Drain::drain_quiet` (NeoTech/agent-swarm#561): the drain before the last pause check of a round takes a line that comes some time after the line before it, and a stream with no pause does not keep it.

use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use super::{Drain, Event, SETTLE, SETTLE_MAX};

struct Count {
    rx: Receiver<Event>,
    taken: usize,
}

impl Drain for Count {
    fn events(&self) -> &Receiver<Event> {
        &self.rx
    }
    fn handle(&mut self, _event: Event) {
        self.taken += 1;
    }
    fn beat(&self) {}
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
    Count { rx, taken: 0 }
}

#[test]
fn the_quiet_drain_takes_a_line_that_comes_after_a_slow_cursor_write() {
    let mut count = slow(4, Duration::from_millis(50));
    count.drain_quiet(SETTLE, SETTLE_MAX);
    assert_eq!(count.taken, 4);
}

#[test]
fn a_stream_with_no_pause_ends_the_quiet_drain_at_its_limit() {
    let mut count = slow(usize::MAX, Duration::from_millis(5));
    let start = Instant::now();
    count.drain_quiet(SETTLE, Duration::from_millis(300));
    assert!(count.taken > 0);
    assert!(start.elapsed() < Duration::from_secs(5));
}
