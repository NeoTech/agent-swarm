//! End-to-end test of the prompt suggestion rule of `coor wrap` (NeoTech/agent-swarm#483): a `sh` fake tool that shows a dim suggestion in its empty input field, as Claude Code 2.1.346 does, in a real pseudo-terminal (Unix only, no network).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::classify::Action;
use super::deliver::{Deliverer, OTHER_TEXT};
use super::feed::Feed;
use super::pty::{self, Outcome, Run, Terminal};
use super::pty_tests::{dir, lines, timings, NoKeys};
use super::screen::Profile;

/// A fake tool with a framed input field that shows the dim suggestion
/// `yes, write the tests` while it is empty. Mode `replace`: the typed
/// text replaces the suggestion (recorded from Claude Code). Mode `keep`:
/// the suggestion stays after the typed text. Each read goes to the file
/// `got` as `typed`, and Enter as `enter`.
const SUGGEST: &str = r#"#!/bin/sh
dir="$1"; mode="$2"
( while [ ! -e "$dir/stop" ]; do sleep 0.05; done; kill 0 ) &
frame='──────────────────────────────'
nl=$(printf '\n.'); nl=${nl%.}; cr=$(printf '\r')
stty -icanon -echo min 1 time 0
draw() { printf '\033[2J\033[H%s\r\n%s\r\n❯\302\240%s\033[2m%s\033[0m\r\n%s' 'fake tool' "$frame" "$1" "$2" "$frame"; }
draw '' 'yes, write the tests'
text=''
while :; do
  c=$(dd bs=4096 count=1 2>/dev/null; echo .); c=${c%.}
  [ -z "$c" ] && break
  case "$c" in
    *"$nl"*|*"$cr"*) printf 'enter\n' >> "$dir/got"; text=''; draw '' 'yes, write the tests' ;;
    *) printf 'typed\n' >> "$dir/got"; text="$text$c"
       if [ "$mode" = keep ]; then draw "$text " 'yes, write the tests'; else draw "$text" ''; fi ;;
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

/// Run the fake tool in `mode` with the built-in claude profile, send one
/// nudge, wait for the note `until`, and give the lines of `got`.
fn run(mode: &str, until: &str) -> (Vec<String>, Vec<String>, Outcome) {
    let dir = dir(&format!("suggest-{mode}"));
    std::fs::write(dir.0.join("suggest.sh"), SUGGEST).unwrap();
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let (feed, feed_rx) = mpsc::channel();
    let (_keys, keys_rx) = mpsc::channel::<Vec<u8>>();
    let program = vec![
        "sh".to_string(),
        dir.0.join("suggest.sh").display().to_string(),
        dir.0.display().to_string(),
        mode.to_string(),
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
    assert!(noted(&notes, until), "{:?}", notes.lock());
    // The Enter is written after the note of the typed line.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && !lines(&dir.0).iter().any(|l| l == "enter") {
        std::thread::sleep(Duration::from_millis(20));
    }
    let got = lines(&dir.0);
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    let notes = notes.lock().unwrap().clone();
    (got, notes, outcome)
}

#[test]
fn a_nudge_is_typed_over_the_suggestion_and_entered() {
    // Before #483 the suggestion read as text: nothing was typed.
    let (got, notes, outcome) = run("replace", "typed: NUDGE");
    assert_eq!(got.first().map(String::as_str), Some("typed"), "{got:?}");
    assert!(got.iter().any(|l| l == "enter"), "{got:?} {notes:?}");
    assert_eq!(outcome.no_enter, 0, "{notes:?}");
}

#[test]
fn a_suggestion_that_stays_after_the_typed_line_gets_no_enter() {
    let why = format!("coor wrap: no Enter for the typed line: {OTHER_TEXT}");
    let (got, notes, outcome) = run("keep", &why);
    assert!(got.iter().any(|l| l == "typed"), "{got:?}");
    assert!(
        got.iter().all(|l| l != "enter"),
        "no Enter: {got:?} {notes:?}"
    );
    assert_eq!(outcome.no_enter, 1);
}
