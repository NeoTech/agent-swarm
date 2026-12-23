//! End-to-end tests of the built-in codex profile of `coor wrap` (NeoTech/agent-swarm#521): a `sh` fake tool that draws a Codex-like composer (the texts of the issue, codex-cli 0.179) in a real pseudo-terminal (Unix only, no network).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::classify::Action;
use super::deliver::{Deliverer, Timings};
use super::feed::Feed;
use super::pty::{self, Run, Terminal};
use super::pty_tests::{dir, direct, lines, timings, wait_for, NoKeys};
use super::screen::Profile;

/// A fake Codex. The composer is a `›` row between two frame lines, with
/// the dim placeholder `Ask Codex to do anything` while it is empty. Until
/// the file `idle` shows, a status row above the composer changes every
/// 100 ms (`• Working (n • esc to interrupt)`). The typed text shows in the
/// composer; each Enter writes `busy:<text>` or `idle:<text>` to the file
/// `got`.
const CODEX: &str = r#"#!/bin/sh
dir="$1"
( while [ ! -e "$dir/stop" ]; do sleep 0.05; done; kill 0 ) &
frame='────────────────────────────────────────'
nl=$(printf '\n.'); nl=${nl%.}; cr=$(printf '\r')
stty -icanon -echo min 1 time 0
draw() {
  printf '\033[2J\033[H%s\r\n\r\n\r\n%s\r\n' '• Ran cargo test' "$frame"
  if [ -z "$1" ]; then printf '› \033[2m%s\033[0m' 'Ask Codex to do anything'; else printf '› %s' "$1"; fi
  printf '\r\n%s\r\n  ? for shortcuts\033[5;%dH' "$frame" $((${#1} + 3))
}
draw ''
( n=0; while [ ! -e "$dir/idle" ]; do
    n=$((n + 1)); printf '\0337\033[3;1H\033[K• Working (%ss • esc to interrupt)\0338' "$n"; sleep 0.1
  done; printf '\0337\033[3;1H\033[K\0338' ) &
text=''
while :; do
  c=$(dd bs=4096 count=1 2>/dev/null; echo .); c=${c%.}
  [ -z "$c" ] && break
  case "$c" in
    *"$nl"*|*"$cr"*)
      text="$text${c%%["$nl$cr"]*}"
      if [ -e "$dir/idle" ]; then state=idle; else state=busy; fi
      printf '%s:%s\n' "$state" "$text" >> "$dir/got"; text='' ;;
    *) text="$text$c" ;;
  esac
  draw "$text"
done
"#;

type Started = (
    mpsc::Sender<Feed>,
    mpsc::Sender<Vec<u8>>,
    Arc<Mutex<Vec<String>>>,
    std::thread::JoinHandle<Result<pty::Outcome, crate::error::CoorError>>,
);

/// Run the wrapper with the built-in codex profile on the fake Codex in a
/// window of `cols` x 24.
fn start(dir: &std::path::Path, cols: u16) -> Started {
    std::fs::write(dir.join("codex.sh"), CODEX).unwrap();
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let (feed, feed_rx) = mpsc::channel();
    let (keys, keys_rx) = mpsc::channel::<Vec<u8>>();
    let program = vec![
        "sh".to_string(),
        dir.join("codex.sh").display().to_string(),
        dir.display().to_string(),
    ];
    let seen = Arc::clone(&notes);
    let handle = std::thread::spawn(move || {
        let mut note = |line: &str| seen.lock().unwrap().push(line.to_string());
        let profile = Profile::built_in("codex");
        let busy = profile.as_ref().is_some_and(|p| p.input_when_busy);
        // The status row changes every 100 ms: a quiet time of 600 ms sees
        // the turn, as in pty_busy_tests.rs.
        let timings = Timings {
            quiet: Duration::from_millis(600),
            ..timings()
        };
        let deliverer =
            Deliverer::new(timings, Some("NUDGE read the log".into())).type_when_busy(busy);
        let run = Run {
            program: &program,
            env: &[],
            profile,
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
            size: Box::new(move || Some((cols, 24))),
        };
        pty::run(run, terminal)
    });
    (feed, keys, notes, handle)
}

fn end(
    dir: &std::path::Path,
    handle: std::thread::JoinHandle<Result<pty::Outcome, crate::error::CoorError>>,
) -> pty::Outcome {
    std::fs::write(dir.join("stop"), "").unwrap();
    handle.join().unwrap().unwrap()
}

#[test]
fn a_nudge_and_a_direct_line_reach_an_idle_codex() {
    // Before #521 codex had no built-in profile: nothing was typed.
    let dir = dir("codex-idle");
    std::fs::write(dir.0.join("idle"), "").unwrap();
    let (feed, _keys, notes, handle) = start(&dir.0, 120);
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    let nudge = wait_for(&dir.0, 1);
    assert_eq!(nudge, ["idle:NUDGE read the log"], "{:?}", notes.lock());
    let line = "[coor direct · from boss · seq 9] run the tests";
    feed.send(direct(line)).unwrap();
    let want = [
        "idle:NUDGE read the log".to_string(),
        format!("idle:{line}"),
    ];
    assert_eq!(wait_for(&dir.0, 2), want, "{:?}", notes.lock().unwrap());
    let outcome = end(&dir.0, handle);
    assert_eq!((outcome.waiting, outcome.no_enter), (0, 0));
}

#[test]
fn a_direct_line_reaches_codex_during_a_turn_and_the_nudge_waits_for_its_end() {
    let dir = dir("codex-busy");
    let (feed, _keys, notes, handle) = start(&dir.0, 120);
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    feed.send(direct("D1")).unwrap();
    assert_eq!(
        wait_for(&dir.0, 1),
        ["busy:D1"],
        "{:?}",
        notes.lock().unwrap()
    );
    // The nudge waits while the status row changes.
    let deadline = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < deadline {
        assert_eq!(lines(&dir.0).len(), 1, "{:?}", notes.lock().unwrap());
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::write(dir.0.join("idle"), "").unwrap();
    assert_eq!(wait_for(&dir.0, 2), ["busy:D1", "idle:NUDGE read the log"]);
    let outcome = end(&dir.0, handle);
    assert_eq!((outcome.waiting, outcome.no_enter), (0, 0));
}

#[test]
fn nothing_is_typed_into_codex_while_the_user_types() {
    let dir = dir("codex-user");
    std::fs::write(dir.0.join("idle"), "").unwrap();
    let (feed, keys, notes, handle) = start(&dir.0, 120);
    // Wait for the first screen, then the user types text with no Enter.
    std::thread::sleep(Duration::from_millis(300));
    keys.send(b"fix the build".to_vec()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(lines(&dir.0).is_empty(), "{:?}", notes.lock().unwrap());
    // The user sends the text: then the nudge goes into the empty field.
    keys.send(b"\r".to_vec()).unwrap();
    let want = ["idle:fix the build", "idle:NUDGE read the log"];
    assert_eq!(wait_for(&dir.0, 2), want, "{:?}", notes.lock().unwrap());
    let outcome = end(&dir.0, handle);
    assert_eq!(outcome.no_enter, 0);
}
