//! End-to-end tests of `coor wrap` when the input field does not show the typed text in time (NeoTech/agent-swarm#476): `sh` fake tools with no echo or a late echo in a real pseudo-terminal (Unix only, no network); screen form from Claude Code 2.1.346.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::deliver::{Deliverer, Timings};
use super::pty::{self, Outcome, Run, Terminal};
use super::pty_tests::{dir, direct, wait_for, NoKeys};
use super::screen::Profile;

/// A fake tool that draws an empty framed input field and then shows no
/// typed key: the echo is off and it never draws again.
const SILENT: &str = r#"#!/bin/sh
dir="$1"
( while [ ! -e "$dir/stop" ]; do sleep 0.05; done; kill 0 ) &
stty -echo
frame='──────────────────────────────'
printf '\033[2J\033[H%s\r\n%s\r\n❯\302\240\r\n%s\033[3;3H' 'fake tool' "$frame" "$frame"
while IFS= read -r line; do printf '%s\n' "$line" >> "$dir/got"; done
"#;

/// A fake tool that shows the typed text only 1.5 s after it came, as after
/// a stall of the host. Each line that ends with Enter goes to `got`.
const LATE: &str = r#"#!/bin/sh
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
    *) buf="$buf$c"; sleep 1.5; draw "$buf" ;;
  esac
done
"#;

pub(super) fn timings() -> Timings {
    let ms = Duration::from_millis;
    Timings {
        quiet: ms(100),
        keys_idle: ms(0),
        settle: ms(50),
        give_up: ms(500),
        gap: ms(100),
        nudge_gap: ms(0),
        owed: ms(10_000),
        owed_settle: ms(5000),
        quiet_limit: None,
    }
}

/// The feed and the thread of one wrapper on the fake tool `script`.
pub(super) type Started = (
    mpsc::Sender<super::feed::Feed>,
    mpsc::Sender<Vec<u8>>,
    std::thread::JoinHandle<Result<Outcome, crate::error::CoorError>>,
);

/// Start the wrapper on the fake tool `script` with the timings of this
/// file. With `key`, the hook before an Enter presses a key of the user in
/// the gap before the writer lock.
fn start(
    dir: &std::path::Path,
    script: &str,
    notes: &Arc<Mutex<Vec<String>>>,
    key: bool,
) -> Started {
    start_with(dir, script, notes, key, timings())
}

/// [`start`] with other timings.
pub(super) fn start_with(
    dir: &std::path::Path,
    script: &str,
    notes: &Arc<Mutex<Vec<String>>>,
    key: bool,
    timings: Timings,
) -> Started {
    std::fs::write(dir.join("tool.sh"), script).unwrap();
    let (feed, feed_rx) = mpsc::channel();
    let (keys, keys_rx) = mpsc::channel::<Vec<u8>>();
    let press = keys.clone();
    let program = vec![
        "sh".to_string(),
        dir.join("tool.sh").display().to_string(),
        dir.display().to_string(),
    ];
    let seen = Arc::clone(notes);
    let handle = std::thread::spawn(move || {
        let mut note = |line: &str| seen.lock().unwrap().push(line.to_string());
        let mut before_enter = || {
            if key {
                press.send(b"x".to_vec()).unwrap();
                // The key thread records the key before it takes the writer.
                std::thread::sleep(Duration::from_millis(300));
            }
        };
        let run = Run {
            program: &program,
            env: &[],
            profile: Profile::built_in("claude"),
            deliverer: Deliverer::new(timings, None),
            feed: feed_rx,
            note: &mut note,
            trace: true,
            before_enter: Some(&mut before_enter),
            on_spawn: None,
        };
        let terminal = Terminal {
            input: Box::new(NoKeys(keys_rx)),
            output: Box::new(std::io::sink()),
            size: Box::new(|| Some((40, 8))),
        };
        pty::run(run, terminal)
    });
    (feed, keys, handle)
}

#[test]
fn a_line_that_shows_after_the_give_up_time_gets_a_late_enter() {
    let dir = dir("late");
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let (feed, _keys, handle) = start(&dir.0, LATE, &notes, false);
    feed.send(direct("D1 late line")).unwrap();
    assert_eq!(
        wait_for(&dir.0, 1),
        ["D1 late line"],
        "{:?}",
        notes.lock().unwrap()
    );
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!(outcome.no_enter, 0);
    let notes = notes.lock().unwrap();
    let late = "coor wrap: late Enter for the typed line after 1 s";
    let stop = "coor wrap: no Enter for the typed line: the input field did not show \
                the typed text (field: empty, screen: 40x8)";
    assert!(notes.iter().any(|line| line == stop), "{notes:?}");
    assert!(notes.iter().any(|line| line == late), "{notes:?}");
}

/// A key of the user after the decision of a late Enter and before the
/// writer lock: the check under the lock stops the late Enter (#476).
#[test]
fn a_key_before_the_writer_lock_stops_the_late_enter() {
    let dir = dir("late-enter-key");
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let (feed, _keys, handle) = start(&dir.0, LATE, &notes, true);
    feed.send(direct("D1 late line")).unwrap();
    let refused = "coor wrap: no late Enter for the typed line: the user pressed a key \
                   after the text was typed (input: text)";
    let deadline = Instant::now() + Duration::from_secs(15);
    while !notes.lock().unwrap().iter().any(|line| line == refused) {
        assert!(Instant::now() < deadline, "{:?}", notes.lock().unwrap());
        std::thread::sleep(Duration::from_millis(20));
    }
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!(outcome.no_enter, 1);
    assert!(wait_for(&dir.0, 0).is_empty(), "no line got Enter");
}

#[test]
fn the_stop_line_tells_the_field_state_and_the_screen_size() {
    let dir = dir("shown");
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let (feed, _keys, handle) = start(&dir.0, SILENT, &notes, false);
    feed.send(direct("SECRET order")).unwrap();
    let stop = "coor wrap: no Enter for the typed line: the input field did not show \
                the typed text (field: empty, screen: 40x8)";
    let deadline = Instant::now() + Duration::from_secs(15);
    while !notes.lock().unwrap().iter().any(|line| line == stop) {
        assert!(Instant::now() < deadline, "{:?}", notes.lock().unwrap());
        std::thread::sleep(Duration::from_millis(20));
    }
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!(outcome.no_enter, 1);
    // The trace has the form of the screen before the text and at the stop,
    // and no text of the screen: the typed line is only in its own line.
    let notes = notes.lock().unwrap();
    let traces: Vec<&String> = notes
        .iter()
        .filter(|line| line.starts_with("coor wrap: trace "))
        .collect();
    let form = "screen 40x8, cursor 2,2, alternate false, rows 0:t8/d0 | 1:frame | \
                2:prompt t1/d0 | 3:frame | 4:. | 5:. | 6:. | 7:.";
    assert_eq!(
        traces,
        [
            &format!("coor wrap: trace before the typed line: {form}"),
            &format!("coor wrap: trace at the stop: {form}"),
        ],
        "{notes:?}"
    );
    let secret = notes.iter().filter(|line| line.contains("SECRET")).count();
    assert_eq!(secret, 1, "{notes:?}");
}
