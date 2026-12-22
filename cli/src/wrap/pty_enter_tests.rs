//! End-to-end test of the Enter check under the writer lock of `coor wrap` (NeoTech/agent-swarm#450, `docs/decisions/446-coor-wrap.md` item 11): a key of the user between the last `View` and Enter, with the fake tool of pty_tests.rs (Unix only, no network).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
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
/// The feed, the number of hook calls and the thread of one wrapper.
type Started = (
    Sender<Feed>,
    Arc<Mutex<usize>>,
    std::thread::JoinHandle<Result<Outcome, crate::error::CoorError>>,
);

/// The screen of the tool as the user sees it.
#[derive(Clone, Default)]
struct Screen(Arc<Mutex<Vec<u8>>>);

impl Write for Screen {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Screen {
    /// Wait up to 15 s for the text.
    fn shows(&self, text: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if String::from_utf8_lossy(&self.0.lock().unwrap()).contains(text) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }
}

/// What the hook before Enter does.
#[derive(Clone, Copy)]
enum Hook {
    /// Press `x` once, and wait until the tool echoes it. The key thread
    /// records the key before it writes the key to the tool, so the echo
    /// tells that `last_key` holds the key.
    PressKey,
    /// Nothing.
    Nothing,
}

/// Run the wrapper on the fake tool (mode `field`, which echoes the input)
/// with the hook. Gives the feed, the number of hook calls and the thread.
fn start(path: &std::path::Path, notes: Notes, hook: Hook) -> Started {
    let (feed_tx, feed_rx) = mpsc::channel();
    let (keys_tx, keys_rx) = mpsc::channel::<Vec<u8>>();
    let calls = Arc::new(Mutex::new(0usize));
    let counted = Arc::clone(&calls);
    let screen = Screen::default();
    let seen = screen.clone();
    let program = [
        "sh",
        &format!("{}/tool.sh", path.display()),
        &path.display().to_string(),
        "field",
    ]
    .map(String::from);
    let handle = std::thread::spawn(move || {
        let mut note = |line: &str| notes.lock().unwrap().push(line.to_string());
        let mut before_enter = || {
            let mut calls = counted.lock().unwrap();
            *calls += 1;
            if matches!(hook, Hook::PressKey) && *calls == 1 {
                keys_tx.send(b"x".to_vec()).unwrap();
                assert!(seen.shows("NUDGE read the logx"), "no echo of the key");
            }
        };
        let run = Run {
            program: &program,
            env: &[],
            profile: Profile::built_in("claude"),
            deliverer: Deliverer::new(timings(), Some("NUDGE read the log".into())),
            feed: feed_rx,
            note: &mut note,
            trace: false,
            before_enter: Some(&mut before_enter),
            on_spawn: None,
        };
        let terminal = Terminal {
            input: Box::new(NoKeys(keys_rx)),
            output: Box::new(screen),
            size: Box::new(|| Some((120, 24))),
        };
        pty::run(run, terminal)
    });
    (feed_tx, calls, handle)
}

/// Wait up to 15 s for a note that has the text.
fn noted(notes: &Notes, text: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if notes.lock().unwrap().iter().any(|n| n.contains(text)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn a_key_between_the_last_view_and_enter_stops_enter() {
    let dir = dir("latekey");
    let notes = Notes::default();
    let (feed, calls, handle) = start(&dir.0, Arc::clone(&notes), Hook::PressKey);
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    // The deliverer saw no key in its `View` and asked for Enter. Only the
    // check under the writer lock sees the key of the hook.
    let why = format!("no Enter for the typed line: {KEY_AFTER_TEXT} (input: text)");
    assert!(noted(&notes, &why), "{:?}", notes.lock());
    // Many times the delivery timings: an Enter would put a line in the file.
    std::thread::sleep(Duration::from_millis(1000));
    assert!(lines(&dir.0).is_empty(), "{:?}", lines(&dir.0));
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!(*calls.lock().unwrap(), 1, "one Enter was asked for");
    assert_eq!(outcome.no_enter, 1);
    assert_eq!(
        outcome.code, 1,
        "the tool ended with the signal of the test"
    );
    assert!(lines(&dir.0).is_empty(), "{:?}", lines(&dir.0));
}

#[test]
fn the_hook_without_a_key_does_not_stop_enter() {
    let dir = dir("nolatekey");
    let notes = Notes::default();
    let (feed, calls, handle) = start(&dir.0, Arc::clone(&notes), Hook::Nothing);
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    assert_eq!(wait_for(&dir.0, 1), ["NUDGE read the log"]);
    feed.send(direct("quit")).unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!((outcome.code, outcome.no_enter), (7, 0));
    assert_eq!(*calls.lock().unwrap(), 2, "the nudge and quit");
}
