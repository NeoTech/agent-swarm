//! End-to-end tests of `coor wrap` when a stopped tool continues after the bound of the owed Enter and draws an empty field before the typed text (NeoTech/agent-swarm#491): an `sh` fake tool in a real pseudo-terminal (Unix only, no network); rules from docs/decisions/491-wrap-lost-settle.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::deliver::Timings;
use super::pty_shown_tests::{start_with, timings};
use super::pty_tests::{dir, direct, wait_for};

/// A fake tool that stops for 2 s when typed text comes (longer than the
/// bound of the test), then draws the empty field, and shows the text only
/// after the time in the file `delay`. Each line that ends with Enter goes
/// to `got`. This is the order of Claude Code 2.1.346 after `kill -STOP`.
const STALL: &str = r#"#!/bin/sh
dir="$1"
( while [ ! -e "$dir/stop" ]; do sleep 0.05; done; kill 0 ) &
stty -icanon -echo min 1 time 0
frame='──────────────────────────────'
nl=$(printf '\n.'); nl=${nl%.}; cr=$(printf '\r')
draw() { printf '\033[2J\033[H%s\r\n%s\r\n❯\302\240%s\r\n%s' 'fake tool' "$frame" "$1" "$frame"; }
draw ''
buf=''
while :; do
  c=$(dd bs=4096 count=1 2>/dev/null; echo .); c=${c%.}
  [ -z "$c" ] && break
  case "$c" in
    *"$nl"|*"$cr") buf="$buf${c%?}"; printf '%s\n' "$buf" >> "$dir/got"; buf=''; draw '' ;;
    *) buf="$buf$c"; sleep 2; draw ''; sleep "$(cat "$dir/delay")"; draw "$buf" ;;
  esac
done
"#;

/// The timings of the test: the bound is 1 s, the settle time `settle_ms`.
fn stall_timings(settle_ms: u64) -> Timings {
    Timings {
        owed: Duration::from_millis(1000),
        owed_settle: Duration::from_millis(settle_ms),
        ..timings()
    }
}

/// Run one line on the fake tool. Gives the lines with Enter, the count of
/// lines with no Enter and the log notes.
fn run(name: &str, delay: &str, settle_ms: u64) -> (Vec<String>, usize, Vec<String>) {
    let dir = dir(name);
    std::fs::write(dir.0.join("delay"), delay).unwrap();
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let (feed, _keys, handle) = start_with(&dir.0, STALL, &notes, false, stall_timings(settle_ms));
    feed.send(direct("D1 stalled line")).unwrap();
    let got = wait_for(&dir.0, 1);
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    let notes = notes.lock().unwrap().clone();
    (got, outcome.no_enter, notes)
}

/// The index of the first note that starts with `start`.
fn at(notes: &[String], start: &str) -> usize {
    notes
        .iter()
        .position(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no note {start:?}: {notes:?}"))
}

#[test]
fn output_after_the_bound_before_the_text_does_not_lose_the_line() {
    // The text shows 0.5 s after the empty field, in the settle time.
    let (got, no_enter, notes) = run("stall", "0.5", 1500);
    assert_eq!(got, ["D1 stalled line"], "{notes:?}");
    assert_eq!(no_enter, 0, "{notes:?}");
    assert!(
        !notes.iter().any(|line| line.contains("counts as lost")),
        "{notes:?}"
    );
    at(&notes, "coor wrap: late Enter for the typed line after 2 s");
}

#[test]
fn a_lost_line_that_shows_alone_later_gets_its_enter() {
    // The text shows 2.5 s after the empty field, after the settle time of
    // 1 s: the line counts as lost, then gets its Enter when it shows.
    let (got, no_enter, notes) = run("stall-lost", "2.5", 1000);
    assert_eq!(got, ["D1 stalled line"], "{notes:?}");
    assert_eq!(no_enter, 0, "{notes:?}");
    let lost = at(
        &notes,
        "coor wrap: no late Enter for the typed line: the input field showed no text",
    );
    let late = at(&notes, "coor wrap: late Enter for the typed line after 4 s");
    assert!(lost < late, "{notes:?}");
}
