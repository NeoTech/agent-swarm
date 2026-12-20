//! End-to-end test of the input kinds of `coor wrap` (NeoTech/agent-swarm#459): reports of the terminal (xterm "Control Sequences") in the time between the typed text and Enter, with the fake tool of pty_tests.rs (Unix only, no network).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::classify::Action;
use super::deliver::{Deliverer, KEY_AFTER_TEXT};
use super::feed::Feed;
use super::pty::{self, Outcome, Run, Terminal};
use super::pty_tests::{dir, direct, lines, timings, wait_for, NoKeys};
use super::screen::Profile;

type Notes = Arc<Mutex<Vec<String>>>;
type Started = (
    Sender<Feed>,
    Sender<Vec<u8>>,
    std::thread::JoinHandle<Result<Outcome, crate::error::CoorError>>,
);

/// The wrapper on the fake tool, with the trace on and a long wait before
/// Enter, so that the input of the test comes before Enter. The mode
/// `wrapped` draws the field itself, as Claude Code does: a report does not
/// show as text in the field (the tty echo of the mode `field` shows it as
/// `^[[I`, and then the field does not show the typed line, #453).
fn start(path: &std::path::Path, notes: Notes) -> Started {
    let (feed_tx, feed_rx) = mpsc::channel();
    let (keys_tx, keys_rx) = mpsc::channel();
    let program = [
        "sh",
        &format!("{}/tool.sh", path.display()),
        &path.display().to_string(),
        "wrapped",
    ]
    .map(String::from);
    let handle = std::thread::spawn(move || {
        let mut note = |line: &str| notes.lock().unwrap().push(line.to_string());
        let mut timings = timings();
        timings.settle = Duration::from_millis(600);
        let run = Run {
            program: &program,
            env: &[],
            profile: Profile::built_in("claude"),
            deliverer: Deliverer::new(timings, Some("NUDGE read the log".into())),
            feed: feed_rx,
            note: &mut note,
            trace: true,
            before_enter: None,
            on_spawn: None,
        };
        let terminal = Terminal {
            input: Box::new(NoKeys(keys_rx)),
            output: Box::new(std::io::sink()),
            size: Box::new(|| Some((120, 24))),
        };
        pty::run(run, terminal)
    });
    (feed_tx, keys_tx, handle)
}

/// Wait up to 15 s for a note that has the text.
fn noted(notes: &Notes, text: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if notes.lock().unwrap().iter().any(|n| n.contains(text)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

#[test]
fn focus_and_cursor_reports_after_the_text_do_not_stop_enter() {
    let dir = dir("reports");
    let notes = Notes::default();
    let (feed, keys, handle) = start(&dir.0, Arc::clone(&notes));
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    assert!(noted(&notes, "typed: NUDGE"), "{:?}", notes.lock());
    // The reports of a terminal with a client, well inside the wait before
    // Enter. The tool keeps them in its line, but they draw no text.
    keys.send(b"\x1b[I\x1b[12;3R".to_vec()).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    keys.send(b"\x1b[<35;10;4M\x1b[O".to_vec()).unwrap();
    let got = wait_for(&dir.0, 1);
    assert!(
        got[0].starts_with("NUDGE read the log"),
        "{got:?} {:?}",
        notes.lock()
    );
    feed.send(direct("quit")).unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!((outcome.code, outcome.no_enter), (7, 0));
    let notes = notes.lock().unwrap();
    for trace in [
        "coor wrap: input: focus report (ESC [ I)",
        "coor wrap: input: cursor position report (ESC [ 12 … R)",
        "coor wrap: input: mouse report (ESC [ < 35 … M)",
    ] {
        assert!(notes.iter().any(|n| n == trace), "{trace} {notes:?}");
    }
    // At most one line for each kind in a second: focus in and out are one.
    let focus = notes.iter().filter(|n| n.contains("focus report")).count();
    assert_eq!(focus, 1, "{notes:?}");
}

#[test]
fn a_real_key_after_the_text_still_stops_enter_and_the_log_names_its_kind() {
    let dir = dir("realkey");
    let notes = Notes::default();
    let (feed, keys, handle) = start(&dir.0, Arc::clone(&notes));
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    assert!(noted(&notes, "typed: NUDGE"), "{:?}", notes.lock());
    keys.send(b"\x1b[I".to_vec()).unwrap();
    keys.send(b"x".to_vec()).unwrap();
    let why = format!("no Enter for the typed line: {KEY_AFTER_TEXT} (input: text)");
    assert!(noted(&notes, &why), "{:?}", notes.lock());
    assert!(lines(&dir.0).is_empty());
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!((outcome.code, outcome.no_enter), (1, 1));
    assert!(
        notes
            .lock()
            .unwrap()
            .iter()
            .all(|n| !n.contains("input: text") || n.contains(KEY_AFTER_TEXT)),
        "a trace line names no text"
    );
}
