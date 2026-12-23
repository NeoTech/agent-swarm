//! End-to-end tests of an open paste of the user in `coor wrap` (NeoTech/agent-swarm#585, review of PR #586): the fake tool of pty_paste_tests.rs in a real pseudo-terminal keeps each byte that it gets (Unix only, no network).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::deliver::{Deliverer, Timings, KEY_AFTER_TEXT};
use super::feed::Feed;
use super::paste::{END, START};
use super::pty::{self, Outcome, Run, Terminal};
use super::pty_keys::PASTE_OPEN;
use super::pty_paste_tests::{raw, TOOL};
use super::pty_tests::{dir, direct, timings, Dir, NoKeys, Notes};
use super::screen::Profile;

/// The moment at which the hook starts the paste of the user.
#[derive(Clone, Copy, PartialEq)]
enum Gap {
    /// No hook: the test sends the keys.
    None,
    /// Between the step of the deliverer and the write of the line.
    BeforeLine,
    /// Between the last check of the field and Enter.
    BeforeEnter,
}

struct Wrapper {
    dir: Dir,
    feed: Sender<Feed>,
    keys: Sender<Vec<u8>>,
    notes: Notes,
    handle: std::thread::JoinHandle<Result<Outcome, crate::error::CoorError>>,
}

/// The start of a paste of 900 characters.
fn open_paste() -> String {
    format!("{START}{}", "x".repeat(900))
}

fn start(name: &str, timings: Timings, gap: Gap) -> Wrapper {
    let dir = dir(name);
    let path = dir.0.clone();
    std::fs::write(path.join("tool.sh"), TOOL).unwrap();
    std::fs::write(path.join("raw"), "").unwrap();
    let (feed, feed_rx) = mpsc::channel();
    let (keys, keys_rx) = mpsc::channel::<Vec<u8>>();
    let notes = Notes::default();
    let (log, user) = (Arc::clone(&notes), keys.clone());
    let handle = std::thread::spawn(move || {
        let program = [
            "sh".to_string(),
            path.join("tool.sh").display().to_string(),
            path.display().to_string(),
            "on".to_string(),
        ];
        // The user starts a paste, one time. The tool has it before the
        // wrapper goes on.
        let pasted = Mutex::new(false);
        let paste = || {
            if !std::mem::replace(&mut *pasted.lock().unwrap(), true) {
                let before = std::fs::read(path.join("raw")).unwrap().len();
                user.send(open_paste().into_bytes()).unwrap();
                raw(&path, before + open_paste().len());
            }
        };
        let mut note = |line: &str| {
            log.lock().unwrap().push(line.to_string());
            if gap == Gap::BeforeLine && line.contains("trace before the typed line") {
                paste();
            }
        };
        let mut before_enter = || {
            if gap == Gap::BeforeEnter {
                paste();
            }
        };
        let claude = Profile::built_in("claude");
        let mark = claude.as_ref().and_then(|p| p.paste_mark.clone());
        let run = Run {
            program: &program,
            env: &[],
            profile: claude,
            deliverer: Deliverer::new(timings, None).paste_mark(mark),
            feed: feed_rx,
            note: &mut note,
            trace: gap == Gap::BeforeLine,
            before_enter: Some(&mut before_enter),
            on_spawn: None,
        };
        let terminal = Terminal {
            input: Box::new(NoKeys(keys_rx)),
            output: Box::new(std::io::sink()),
            size: Box::new(|| Some((160, 24))),
        };
        pty::run(run, terminal)
    });
    Wrapper {
        dir,
        feed,
        keys,
        notes,
        handle,
    }
}

impl Wrapper {
    fn count(&self, text: &str) -> usize {
        let notes = self.notes.lock().unwrap();
        notes.iter().filter(|line| line.contains(text)).count()
    }

    /// Wait up to 15 s for a log line.
    fn noted(&self, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while self.count(text) == 0 {
            assert!(Instant::now() < deadline, "{text} {:?}", self.notes.lock());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn end(self) -> Outcome {
        std::fs::write(self.dir.0.join("stop"), "").unwrap();
        self.handle.join().unwrap().unwrap()
    }
}

/// The case of the review, with the times of a real run: the user pauses for
/// more than the 3 seconds with no key.
#[test]
fn an_open_paste_of_the_user_holds_a_direct_message_until_it_ends() {
    let w = start("open-paste", Timings::default(), Gap::None);
    let pause = Duration::from_millis(4500);
    let mut want = open_paste();
    w.keys.send(want.clone().into_bytes()).unwrap();
    assert_eq!(raw(&w.dir.0, want.len()), want);
    w.feed.send(direct("D1")).unwrap();
    std::thread::sleep(pause);
    assert_eq!(raw(&w.dir.0, 0), want, "nothing goes into the paste");
    assert_eq!(w.count(PASTE_OPEN), 1, "{:?}", w.notes.lock());
    // The paste ends: its text is in the field, so the line still waits.
    w.keys.send(END.into()).unwrap();
    want += END;
    assert_eq!(raw(&w.dir.0, want.len()), want);
    std::thread::sleep(pause);
    assert_eq!(raw(&w.dir.0, 0), want, "the field has text of the user");
    assert_eq!(w.count("typed:"), 0, "{:?}", w.notes.lock());
    // The user sends the text: the field is empty and the line goes.
    w.keys.send(b"\r".to_vec()).unwrap();
    want += &format!("\r{START}D1{END}\r");
    assert_eq!(raw(&w.dir.0, want.len()), want, "{:?}", w.notes.lock());
    assert_eq!(w.count(PASTE_OPEN), 1, "{:?}", w.notes.lock());
    let outcome = w.end();
    assert_eq!((outcome.waiting, outcome.no_enter), (0, 0));
}

/// The user starts the paste after the last check and before the write. The
/// end never comes: the line goes back to the queue and stays there.
#[test]
fn a_paste_that_opens_just_before_the_write_holds_the_line() {
    let w = start("open-line", timings(), Gap::BeforeLine);
    w.feed.send(direct("D1")).unwrap();
    w.noted(PASTE_OPEN);
    // Many times the delivery timings.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(raw(&w.dir.0, 0), open_paste(), "{:?}", w.notes.lock());
    assert_eq!(w.count("typed:"), 0, "{:?}", w.notes.lock());
    assert_eq!(w.count(PASTE_OPEN), 1, "{:?}", w.notes.lock());
    let outcome = w.end();
    assert_eq!((outcome.waiting, outcome.no_enter), (1, 0));
}

/// The user starts the paste after the last check and before Enter: no
/// Enter goes, and the next line waits.
#[test]
fn a_paste_that_opens_just_before_enter_stops_the_enter() {
    let w = start("open-enter", timings(), Gap::BeforeEnter);
    w.feed.send(direct("D1")).unwrap();
    w.noted(&format!("{KEY_AFTER_TEXT} (input: "));
    w.feed.send(direct("D2")).unwrap();
    w.noted(PASTE_OPEN);
    std::thread::sleep(Duration::from_millis(1500));
    let want = format!("{START}D1{END}{}", open_paste());
    assert_eq!(raw(&w.dir.0, 0), want, "{:?}", w.notes.lock());
    assert_eq!(w.count(PASTE_OPEN), 1, "{:?}", w.notes.lock());
    let outcome = w.end();
    assert_eq!((outcome.waiting, outcome.no_enter), (1, 1));
}
