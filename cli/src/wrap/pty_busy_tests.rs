//! End-to-end tests of a direct line during a turn (NeoTech/agent-swarm#464) and of the quiet limit (#477) in `coor wrap`: a `sh` fake tool that writes a spinner while its framed input field shows, in a real pseudo-terminal (Unix only, no network); screen form from Claude Code 2.1.346.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::classify::Action;
use super::deliver::{Deliverer, Timings};
use super::feed::Feed;
use super::pty::{self, Run, Terminal};
use super::pty_tests::{dir, direct, lines, wait_for, NoKeys};
use super::screen::Profile;

/// A fake tool in a turn. A spinner line at the top changes every 100 ms
/// until the file `idle` shows. The framed input field stays empty below
/// it, as in Claude Code. Each typed line is queued: it goes to the file
/// `got` with the mark `busy:` while the spinner runs, else `idle:`.
const BUSY: &str = r#"#!/bin/sh
dir="$1"
( while [ ! -e "$dir/stop" ]; do sleep 0.05; done; kill 0 ) &
frame='──────────────────────────────'
printf '\033[2J\033[H%s\r\n%s\r\n❯\302\240\r\n%s\033[3;3H' 'fake tool' "$frame" "$frame"
( n=0; while [ ! -e "$dir/idle" ]; do
    n=$((n + 1)); printf '\0337\033[1;1H\033[K* Working (%s)\0338' "$n"; sleep 0.1
  done ) &
while IFS= read -r line; do
  if [ -e "$dir/idle" ]; then state=idle; else state=busy; fi
  printf '%s:%s\n' "$state" "$line" >> "$dir/got"
  printf '\033[3;1H\033[K❯\302\240\033[3;3H'
done
"#;

fn timings(quiet_limit: Option<Duration>) -> Timings {
    let ms = Duration::from_millis;
    Timings {
        quiet: ms(600),
        keys_idle: ms(0),
        settle: ms(50),
        give_up: ms(3000),
        gap: ms(200),
        nudge_gap: ms(0),
        owed: ms(10_000),
        owed_settle: ms(5000),
        quiet_limit,
    }
}

/// The feed, the notes and the thread of a wrapper on the fake tool.
type Started = (
    mpsc::Sender<Feed>,
    mpsc::Sender<Vec<u8>>,
    Arc<Mutex<Vec<String>>>,
    std::thread::JoinHandle<Result<pty::Outcome, crate::error::CoorError>>,
);

fn start(dir: &std::path::Path, quiet_limit: Option<Duration>) -> Started {
    std::fs::write(dir.join("busy.sh"), BUSY).unwrap();
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let (feed, feed_rx) = mpsc::channel();
    let (keys, keys_rx) = mpsc::channel::<Vec<u8>>();
    let program = vec![
        "sh".to_string(),
        dir.join("busy.sh").display().to_string(),
        dir.display().to_string(),
    ];
    let seen = Arc::clone(&notes);
    let handle = std::thread::spawn(move || {
        let mut note = |line: &str| seen.lock().unwrap().push(line.to_string());
        let deliverer =
            Deliverer::new(timings(quiet_limit), Some("NUDGE".into())).type_when_busy(true);
        let run = Run {
            program: &program,
            env: &[],
            profile: Profile::built_in("claude"),
            deliverer,
            feed: feed_rx,
            note: &mut note,
            trace: false,
            before_enter: None,
            on_spawn: None,
        };
        let terminal = Terminal {
            input: Box::new(NoKeys(keys_rx)),
            output: Box::new(std::io::sink()),
            size: Box::new(|| Some((80, 24))),
        };
        pty::run(run, terminal)
    });
    (feed, keys, notes, handle)
}

#[test]
fn a_direct_line_arrives_during_the_turn_and_the_nudge_waits_for_its_end() {
    let dir = dir("busy");
    // No quiet limit: the nudge waits for the end of the turn.
    let (feed, _keys, notes, handle) = start(&dir.0, None);
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    // D1 contains a dialog text: in the field it is text, not a dialog (#449).
    feed.send(direct("D1 Do you want to rebase?")).unwrap();
    feed.send(direct("D2")).unwrap();
    let (d1, d2) = ("busy:D1 Do you want to rebase?", "busy:D2");
    assert_eq!(wait_for(&dir.0, 2), [d1, d2], "{:?}", notes.lock().unwrap());
    // The nudge waits while the tool writes: many times the timings.
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        assert_eq!(lines(&dir.0).len(), 2, "{:?}", notes.lock().unwrap());
        std::thread::sleep(Duration::from_millis(50));
    }
    // The end of the turn: the nudge goes.
    std::fs::write(dir.0.join("idle"), "").unwrap();
    assert_eq!(wait_for(&dir.0, 3), [d1, d2, "idle:NUDGE"]);
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!((outcome.waiting, outcome.no_enter), (0, 0));
}

#[test]
fn by_default_a_nudge_reaches_a_tool_that_never_stops_writing_like_a_direct_message() {
    // #477, option 2: the default `quiet_limit` (0) types the nudge when
    // the field shows and is empty, also while the screen changes.
    let dir = dir("busy-default");
    let (feed, _keys, notes, handle) = start(&dir.0, Timings::default().quiet_limit);
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    assert_eq!(
        wait_for(&dir.0, 1),
        ["busy:NUDGE"],
        "{:?}",
        notes.lock().unwrap()
    );
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!((outcome.waiting, outcome.no_enter), (0, 0));
}

#[test]
fn a_nudge_reaches_a_tool_that_never_stops_writing_after_the_quiet_limit() {
    // #477: a background subagent draws its timer each second while the
    // session waits for the user, so the screen is never quiet. The fake
    // tool here writes every 100 ms and never stops.
    let dir = dir("busy-limit");
    let limit = Duration::from_millis(1200);
    let (feed, _keys, notes, handle) = start(&dir.0, Some(limit));
    let sent = Instant::now();
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    // Before the limit: nothing, although the field is empty.
    while sent.elapsed() < limit - Duration::from_millis(300) {
        assert!(lines(&dir.0).is_empty(), "{:?}", notes.lock().unwrap());
        std::thread::sleep(Duration::from_millis(50));
    }
    // After the limit: the nudge is typed while the tool still writes.
    assert_eq!(wait_for(&dir.0, 1), ["busy:NUDGE"]);
    assert!(sent.elapsed() >= limit, "{:?}", sent.elapsed());
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!((outcome.waiting, outcome.no_enter), (0, 0));
}
