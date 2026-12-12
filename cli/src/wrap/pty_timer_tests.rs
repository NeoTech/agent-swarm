//! End-to-end test of a nudge while the tool redraws a timer in `coor wrap` (NeoTech/agent-swarm#477): a `sh` fake tool that redraws one row each second above or below its empty framed input field, in a real pseudo-terminal (Unix only, no network); screen form from Claude Code 2.1.346 with a background agent.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::classify::Action;
use super::deliver::{Deliverer, Timings};
use super::feed::Feed;
use super::pty::{self, Outcome, Run, Terminal};
use super::pty_tests::{dir, lines, wait_for, Dir, NoKeys};
use super::screen::Profile;
use crate::error::CoorError;

/// A fake tool with a running background agent. Its timer row changes each
/// second until the file `idle` shows, at row `$2` (2: above the field, 5:
/// below it). The framed input field stays empty. Each typed line goes to
/// the file `got` with the mark `timer:` while the timer runs, else `idle:`.
const TIMER: &str = r#"#!/bin/sh
dir="$1"; row="$2"
( while [ ! -e "$dir/stop" ]; do sleep 0.05; done; kill 0 ) &
frame='──────────────────────────────'
if [ "$row" = 2 ]; then top=3; else top=2; fi
prompt=$((top + 1))
draw_field() {
  printf '\033[%s;1H\033[K%s\r\n\033[K❯\302\240\r\n\033[K%s\033[%s;3H' "$top" "$frame" "$frame" "$prompt"
}
printf '\033[2J\033[H%s' 'fake tool'
draw_field
( n=0; while [ ! -e "$dir/idle" ]; do
    n=$((n + 1))
    printf '\0337\033[%s;1H\033[K  1 background agent (%ss)\0338' "$row" "$n"; sleep 1
  done ) &
while IFS= read -r line; do
  if [ -e "$dir/idle" ]; then state=idle; else state=timer; fi
  printf '%s:%s\n' "$state" "$line" >> "$dir/got"
  draw_field
done
"#;

/// The real quiet time: a redraw each second keeps the tool busy.
fn timings() -> Timings {
    let ms = Duration::from_millis;
    Timings {
        quiet: ms(1500),
        keys_idle: ms(0),
        settle: ms(50),
        give_up: ms(3000),
        gap: ms(100),
        nudge_gap: ms(0),
        owed: ms(10_000),
    }
}

type Handle = JoinHandle<Result<Outcome, CoorError>>;

fn start(name: &str, row: u8, nudge_when_busy: bool) -> (Dir, Sender<Feed>, Handle) {
    let dir = dir(name);
    let script: PathBuf = dir.0.join("timer.sh");
    std::fs::write(&script, TIMER).unwrap();
    let (feed, feed_rx) = mpsc::channel();
    let (keys, keys_rx) = mpsc::channel::<Vec<u8>>();
    let program = vec![
        "sh".to_string(),
        script.display().to_string(),
        dir.0.display().to_string(),
        row.to_string(),
    ];
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let handle = std::thread::spawn(move || {
        let _keys = keys;
        let mut note = |line: &str| notes.lock().unwrap().push(line.to_string());
        let deliverer = Deliverer::new(timings(), Some("NUDGE".into()))
            .type_when_busy(true)
            .nudge_when_busy(nudge_when_busy);
        let run = Run {
            program: &program,
            env: &[],
            profile: Profile::built_in("claude"),
            deliverer,
            feed: feed_rx,
            note: &mut note,
            trace: false,
            before_enter: None,
        };
        let terminal = Terminal {
            input: Box::new(NoKeys(keys_rx)),
            output: Box::new(std::io::sink()),
            size: Box::new(|| Some((80, 24))),
        };
        pty::run(run, terminal)
    });
    (dir, feed, handle)
}

fn stop(dir: &Dir, handle: Handle) {
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!((outcome.waiting, outcome.no_enter), (0, 0));
}

#[test]
fn a_nudge_goes_while_a_timer_row_changes_each_second() {
    for (name, row) in [("timer-above", 2), ("timer-below", 5)] {
        let (dir, feed, handle) = start(name, row, true);
        // Two redraws of the timer: the field is drawn, the tool is busy.
        std::thread::sleep(Duration::from_millis(2200));
        let sent = Instant::now();
        feed.send(Feed::Action(Action::Nudge)).unwrap();
        assert_eq!(wait_for(&dir.0, 1), ["timer:NUDGE"], "{name}");
        assert!(sent.elapsed() < Duration::from_secs(3), "{name}");
        stop(&dir, handle);
    }
}

#[test]
fn hold_keeps_the_nudge_until_the_timer_stops() {
    let (dir, feed, handle) = start("timer-hold", 5, false);
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    // Many redraws of the timer: the nudge waits.
    let deadline = Instant::now() + Duration::from_millis(3500);
    while Instant::now() < deadline {
        assert!(lines(&dir.0).is_empty());
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::write(dir.0.join("idle"), "").unwrap();
    assert_eq!(wait_for(&dir.0, 1), ["idle:NUDGE"]);
    stop(&dir, handle);
}
