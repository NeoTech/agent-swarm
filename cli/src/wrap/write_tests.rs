//! Tests of the write step of `coor wrap` (write.rs, NeoTech/agent-swarm#453): no Enter after a key of the user, the lock order, and the log of a failed write.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;

/// A tool that keeps what it gets.
#[derive(Clone, Default)]
struct Tool(Arc<Mutex<Vec<u8>>>);

impl Write for Tool {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A tool that has gone: each write fails.
struct Gone;

impl Write for Gone {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn writer(tool: impl Write + Send + 'static) -> Writer {
    Mutex::new(Box::new(tool))
}

/// The last key at this time, and no open paste.
fn keys(last: Instant) -> Keys {
    Keys {
        last,
        kind: Kind::Text,
        paste_open: false,
        paste_mark: false,
    }
}

#[test]
fn an_open_paste_of_the_user_stops_the_line_and_the_enter() {
    let tool = Tool::default();
    let w = writer(tool.clone());
    let mut notes = Vec::new();
    let mut note = |n: &str| notes.push(n.to_string());
    assert_eq!(type_line(&w, "D1", || Way::Hold, &mut note), None);
    // Also when the time of the key is not after the line, or not known.
    let last = Instant::now();
    let open = Keys {
        paste_open: true,
        ..keys(last)
    };
    for typed_at in [Some(last + Duration::from_secs(1)), None] {
        let got = enter(&w, typed_at, || open);
        assert_eq!(got, Enter::KeyAfterText(Kind::Paste));
    }
    assert!(tool.0.lock().unwrap().is_empty());
    assert!(notes.is_empty(), "no typed line in the log: {notes:?}");
}

/// The keys of the user as the key thread shows them: the classifier read
/// the first part, and the next part comes at the second check of Enter.
fn split_input(first: &'static [u8], rest: &'static [u8], last: Instant) -> impl Fn() -> Keys {
    use super::super::input::Input;
    let mut input = Input::default();
    input.feed(first);
    let state = std::cell::RefCell::new((input, 0));
    move || {
        let (input, checks) = &mut *state.borrow_mut();
        *checks += 1;
        let key = (*checks == 2 && input.feed(rest).key.is_some()).then(Instant::now);
        Keys {
            last: key.unwrap_or(last),
            kind: Kind::Paste,
            paste_open: input.paste_open(),
            paste_mark: input.paste_mark(),
        }
    }
}

#[test]
fn a_cut_report_that_looks_like_a_paste_start_delays_enter_and_does_not_stop_it() {
    // #587 review: a cursor report `ESC [ 20 ; 5 R` that a read cuts after
    // `ESC [ 20` has the first bytes of a paste start. It is no key.
    let tool = Tool::default();
    let w = writer(tool.clone());
    let typed_at = Instant::now();
    let keys = split_input(b"\x1b[20", b";5R", typed_at);
    assert_eq!(enter(&w, Some(typed_at), keys), Enter::Sent);
    assert_eq!(*tool.0.lock().unwrap(), b"\r");
    // The rest of a real paste start stops Enter.
    let keys = split_input(b"\x1b[20", b"0~x", typed_at);
    assert_eq!(
        enter(&w, Some(typed_at), keys),
        Enter::KeyAfterText(Kind::Paste)
    );
    // A mark with no rest stops Enter after MARK_WAIT, as an open paste.
    let keys = split_input(b"\x1b[20", b"", typed_at);
    let start = Instant::now();
    assert_eq!(
        enter(&w, Some(typed_at), keys),
        Enter::KeyAfterText(Kind::Paste)
    );
    assert!(start.elapsed() >= MARK_WAIT);
    assert_eq!(*tool.0.lock().unwrap(), b"\r");
}

#[test]
fn a_key_after_the_typed_text_gives_no_enter_at_the_write_step() {
    let tool = Tool::default();
    let w = writer(tool.clone());
    let typed_at = Instant::now();
    let key = typed_at + Duration::from_millis(1);
    let got = enter(&w, Some(typed_at), || keys(key));
    assert_eq!(got, Enter::KeyAfterText(Kind::Text));
    assert!(
        tool.0.lock().unwrap().is_empty(),
        "no Enter went to the tool"
    );
}

#[test]
fn a_key_before_the_typed_text_lets_enter_go() {
    let tool = Tool::default();
    let w = writer(tool.clone());
    let key = Instant::now();
    let typed_at = key + Duration::from_millis(1);
    assert_eq!(enter(&w, Some(typed_at), || keys(key)), Enter::Sent);
    // The same time is not after the text.
    assert_eq!(enter(&w, Some(key), || keys(key)), Enter::Sent);
    assert_eq!(*tool.0.lock().unwrap(), b"\r\r");
}

#[test]
fn the_last_key_is_read_while_the_writer_is_locked() {
    let w = writer(Tool::default());
    let now = Instant::now();
    let got = enter(&w, Some(now), || {
        assert!(w.try_lock().is_err(), "the writer must be locked first");
        keys(now)
    });
    assert_eq!(got, Enter::Sent);
}

#[test]
fn a_key_thread_that_waits_for_the_writer_comes_after_enter() {
    // The key thread of pty.rs: it sets the key time, then writes the key.
    // Here the key comes while Enter holds the writer: it goes after Enter.
    let tool = Tool::default();
    let w = Arc::new(writer(tool.clone()));
    let typed_at = Instant::now();
    let (started_tx, started) = std::sync::mpsc::channel();
    let to_tool = Arc::clone(&w);
    let got = enter(&w, Some(typed_at), || {
        let (started_tx, to_tool) = (started_tx.clone(), Arc::clone(&to_tool));
        let key = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            lock(&to_tool).write_all(b"x").unwrap();
        });
        started.recv().unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(!key.is_finished(), "the key waits for the writer");
        drop(key); // The thread ends after Enter; the test waits for its byte.
        keys(typed_at)
    });
    assert_eq!(got, Enter::Sent);
    let deadline = Instant::now() + Duration::from_secs(5);
    while tool.0.lock().unwrap().len() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*tool.0.lock().unwrap(), b"\rx");
}

#[test]
fn a_typed_line_is_logged_as_typed() {
    let tool = Tool::default();
    let mut notes = Vec::new();
    let mut note = |n: &str| notes.push(n.to_string());
    let written = type_line(&writer(tool.clone()), "D1", || Way::Keys, &mut note);
    assert_eq!(written, Some(true));
    assert_eq!(notes, ["coor wrap: typed: D1"]);
    assert_eq!(*tool.0.lock().unwrap(), b"D1");
}

#[test]
fn the_paste_mode_is_read_while_the_writer_is_locked() {
    let w = writer(Tool::default());
    let mode = || {
        assert!(w.try_lock().is_err(), "the writer must be locked first");
        Way::Paste
    };
    assert_eq!(type_line(&w, "D1", mode, &mut |_| {}), Some(true));
}

#[test]
fn a_failed_write_of_the_line_says_so_and_has_no_typed_line() {
    let mut notes = Vec::new();
    let mut note = |n: &str| notes.push(n.to_string());
    let written = type_line(&writer(Gone), "D1", || Way::Paste, &mut note);
    assert_eq!(written, Some(false));
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].starts_with("coor wrap: "), "{notes:?}");
    assert!(notes[0].contains("failed"), "{notes:?}");
    assert!(notes.iter().all(|n| !n.contains("typed:")), "{notes:?}");
}

#[test]
fn a_failed_type_step_gives_no_enter_for_a_line_that_shows() {
    use super::super::classify::Action;
    use super::super::deliver::{Step, Timings, View};
    use super::super::screen::{visible, Field};
    let (t0, sent) = (Instant::now(), 1_797_084_300);
    let view = |field, text: &str| View {
        field,
        text: visible(text),
        quiet: Duration::from_secs(600),
        keys_idle: Duration::from_secs(600),
        clock: sent,
    };
    let mut d = Deliverer::new(Timings::default(), None);
    d.push(Action::Direct {
        line: "D1".into(),
        sent,
    });
    assert_eq!(d.step(t0, view(Field::Empty, "")), Step::Type("D1".into()));
    let mut notes = Vec::new();
    let mut note = |n: &str| notes.push(n.to_string());
    assert_eq!(
        type_step(&writer(Gone), &mut d, "D1", || Way::Paste, t0, &mut note),
        Line::Failed
    );
    // A part of the line in the field (or all of it) gets no Enter.
    let later = t0 + Duration::from_millis(400);
    assert_eq!(d.step(later, view(Field::Text, "D1")), Step::Wait);
    // A good write gives the time for the Enter step.
    let tool = Tool::default();
    assert_eq!(
        type_step(&writer(tool), &mut d, "D2", || Way::Paste, later, &mut note),
        Line::Typed(later)
    );
    assert!(
        notes.iter().all(|n| n != "coor wrap: typed: D1"),
        "{notes:?}"
    );
}

#[test]
fn a_failed_write_of_enter_says_so() {
    let now = Instant::now();
    match enter(&writer(Gone), Some(now), || keys(now)) {
        Enter::Failed(line) => {
            assert!(line.starts_with("coor wrap: "), "{line}");
            assert!(line.contains("Enter"), "{line}");
        }
        other => panic!("{other:?}"),
    }
}
