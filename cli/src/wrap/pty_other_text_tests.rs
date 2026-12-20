//! End-to-end test of the Enter rule of `coor wrap` (NeoTech/agent-swarm#453): a `sh` fake tool that shows a different text in its input field after the typed text, in a real pseudo-terminal (Unix only, no network).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::classify::Action;
use super::deliver::{Deliverer, OTHER_TEXT};
use super::feed::Feed;
use super::pty::{self, Run, Terminal};
use super::pty_tests::{dir, lines, timings, NoKeys};
use super::screen::Profile;

/// A fake tool with a framed input field. It does not show the typed text:
/// it shows a text of its own in the field (as a tool that completes the
/// input, or a menu at the left edge). Each read goes to the file `got` as
/// `typed`, and Enter as `enter`.
const OTHER: &str = r#"#!/bin/sh
dir="$1"
( while [ ! -e "$dir/stop" ]; do sleep 0.05; done; kill 0 ) &
frame='──────────────────────────────'
cr=$(printf '\r')
stty -icanon -echo min 1 time 0
draw() { printf '\033[2J\033[H%s\r\n%s\r\n❯\302\240%s\r\n%s' 'fake tool' "$frame" "$1" "$frame"; }
draw ''
while :; do
  c=$(dd bs=4096 count=1 2>/dev/null; echo .); c=${c%.}
  [ -z "$c" ] && break
  case "$c" in
    *"$cr"*) printf 'enter\n' >> "$dir/got" ;;
    *) printf 'typed\n' >> "$dir/got"; draw 'a menu entry of the tool' ;;
  esac
done
"#;

/// Wait up to 15 s for a note that has the text.
fn noted(notes: &Mutex<Vec<String>>, text: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if notes.lock().unwrap().iter().any(|n| n.contains(text)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn a_field_with_a_different_text_gets_no_enter() {
    let dir = dir("other");
    std::fs::write(dir.0.join("other.sh"), OTHER).unwrap();
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let (feed, feed_rx) = mpsc::channel();
    let (_keys, keys_rx) = mpsc::channel::<Vec<u8>>();
    let program = vec![
        "sh".to_string(),
        dir.0.join("other.sh").display().to_string(),
        dir.0.display().to_string(),
    ];
    let seen = Arc::clone(&notes);
    let handle = std::thread::spawn(move || {
        let mut note = |line: &str| seen.lock().unwrap().push(line.to_string());
        let run = Run {
            program: &program,
            env: &[],
            profile: Profile::built_in("claude"),
            deliverer: Deliverer::new(timings(), Some("NUDGE read the log".into())),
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
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    assert!(noted(&notes, "typed: NUDGE"), "{:?}", notes.lock());
    let why = format!("coor wrap: no Enter for the typed line: {OTHER_TEXT}");
    assert!(noted(&notes, &why), "{:?}", notes.lock());
    let got = lines(&dir.0);
    assert!(got.iter().any(|l| l == "typed"), "{got:?}");
    assert!(got.iter().all(|l| l != "enter"), "no Enter: {got:?}");
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!(outcome.no_enter, 1);
}
