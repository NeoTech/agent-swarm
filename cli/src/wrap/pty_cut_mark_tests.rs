//! End-to-end tests of a cut start mark of the user just before Enter in `coor wrap` (NeoTech/agent-swarm#587, review of PR #609): a `sh` fake tool in a real pseudo-terminal can change its input field while the mark is cut (Unix only, no network).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use super::deliver::{Deliverer, KEY_AFTER_TEXT, OTHER_TEXT};
use super::pty::{self, Outcome, Run, Terminal};
use super::pty_tests::{dir, direct, timings, NoKeys, Notes, Output};
use super::screen::Profile;

/// A fake tool with a framed input field. It shows the line `D1`, and the
/// text `OTHER` when the file `other` exists. Each byte goes to `raw`.
const TOOL: &str = r#"#!/bin/sh
LC_ALL=C; export LC_ALL
dir="$1"
frame='──────────────────────────────'
draw() { printf '\033[2J\033[H%s\r\n%s\r\n❯\302\240%s\r\n%s' 'fake tool' "$frame" "$1" "$frame"; }
stty raw -echo
( while [ ! -e "$dir/stop" ]; do sleep 0.05; done; kill -9 $$ ) &
( while [ ! -e "$dir/stop" ]; do
    [ -e "$dir/other" ] && draw OTHER && break
    sleep 0.02
  done ) &
draw ''
while :; do
  c=$(dd bs=4096 count=1 2>/dev/null; echo .); c=${c%.}
  [ -z "$c" ] && break
  printf '%s' "$c" >> "$dir/raw"
  case "$c" in *D1*) draw D1 ;; esac
done
"#;

/// The time from the cut start, or from the new drawing, to the rest.
const PAUSE: Duration = Duration::from_millis(300);

/// Type `D1`. Just before its Enter the terminal of the user sends
/// `ESC [ 20`, and `rest` after `PAUSE`. With `redraw`, the field changes
/// between them. Gives the bytes of the tool, the log and the outcome.
fn run(name: &str, redraw: bool, rest: &'static [u8]) -> (String, Vec<String>, Outcome) {
    let dir = dir(name);
    let path = dir.0.clone();
    std::fs::write(path.join("tool.sh"), TOOL).unwrap();
    std::fs::write(path.join("raw"), "").unwrap();
    let (feed, feed_rx) = mpsc::channel();
    let (keys, keys_rx) = mpsc::channel::<Vec<u8>>();
    let notes = Notes::default();
    let log = Arc::clone(&notes);
    let screen = Output::default();
    let output = screen.clone();
    let handle = std::thread::spawn(move || {
        let program = [
            "sh".to_string(),
            path.join("tool.sh").display().to_string(),
            path.display().to_string(),
        ];
        let mut sent = false;
        let mut before_enter = || {
            if std::mem::replace(&mut sent, true) {
                return;
            }
            keys.send(b"\x1b[20".to_vec()).unwrap();
            let raw = || std::fs::read_to_string(path.join("raw")).unwrap();
            let deadline = Instant::now() + Duration::from_secs(15);
            while !raw().ends_with("\x1b[20") {
                assert!(Instant::now() < deadline, "the tool has no cut start");
                std::thread::sleep(Duration::from_millis(5));
            }
            // The rest comes while the wrapper goes on.
            let (path, keys, seen) = (path.clone(), keys.clone(), screen.clone());
            std::thread::spawn(move || {
                if redraw {
                    std::fs::write(path.join("other"), "").unwrap();
                    assert!(seen.shows("OTHER"), "no new drawing");
                }
                std::thread::sleep(PAUSE);
                keys.send(rest.to_vec()).unwrap();
            });
        };
        let mut note = |line: &str| log.lock().unwrap().push(line.to_string());
        let run = Run {
            program: &program,
            env: &[],
            profile: Profile::built_in("claude"),
            deliverer: Deliverer::new(timings(), None),
            feed: feed_rx,
            note: &mut note,
            trace: false,
            before_enter: Some(&mut before_enter),
            on_spawn: None,
        };
        let terminal = Terminal {
            input: Box::new(NoKeys(keys_rx)),
            output: Box::new(output),
            size: Box::new(|| Some((80, 24))),
        };
        pty::run(run, terminal)
    });
    feed.send(direct("D1")).unwrap();
    // Until Enter or the log line of no Enter, then a time for a late byte.
    let raw = || std::fs::read_to_string(dir.0.join("raw")).unwrap();
    let no_enter = || notes.lock().unwrap().iter().any(|n| n.contains("no Enter"));
    let deadline = Instant::now() + Duration::from_secs(15);
    while !raw().contains('\r') && !no_enter() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(PAUSE * 2);
    let got = raw();
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    let notes = notes.lock().unwrap().clone();
    (got, notes, outcome)
}

#[test]
fn a_field_that_changes_while_a_report_is_cut_gets_no_enter() {
    let (got, notes, outcome) = run("cut-other", true, b";5R");
    assert_eq!(got, "D1\x1b[20;5R", "no Enter: {notes:?}");
    assert!(notes.iter().any(|n| n.contains(OTHER_TEXT)), "{notes:?}");
    assert_eq!(outcome.no_enter, 1);
}

#[test]
fn a_cut_report_delays_the_enter_of_a_line_that_still_shows() {
    let (got, notes, outcome) = run("cut-same", false, b";5R");
    assert_eq!(got, "D1\x1b[20;5R\r", "{notes:?}");
    assert_eq!(outcome.no_enter, 0, "{notes:?}");
}

#[test]
fn the_rest_of_a_paste_start_stops_the_enter() {
    let (got, notes, outcome) = run("cut-paste", false, b"0~x");
    assert_eq!(got, "D1\x1b[200~x", "{notes:?}");
    let key = notes.iter().any(|n| n.contains(KEY_AFTER_TEXT));
    assert!(key, "{notes:?}");
    assert_eq!(outcome.no_enter, 1);
}
