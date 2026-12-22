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

#[test]
fn a_key_after_the_typed_text_gives_no_enter_at_the_write_step() {
    let tool = Tool::default();
    let w = writer(tool.clone());
    let typed_at = Instant::now();
    let key = typed_at + Duration::from_millis(1);
    let got = enter(&w, Some(typed_at), || (key, Kind::Text));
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
    assert_eq!(enter(&w, Some(typed_at), || (key, Kind::Text)), Enter::Sent);
    // The same time is not after the text.
    assert_eq!(enter(&w, Some(key), || (key, Kind::Text)), Enter::Sent);
    assert_eq!(*tool.0.lock().unwrap(), b"\r\r");
}

#[test]
fn the_last_key_is_read_while_the_writer_is_locked() {
    let w = writer(Tool::default());
    let now = Instant::now();
    let got = enter(&w, Some(now), || {
        assert!(w.try_lock().is_err(), "the writer must be locked first");
        (now, Kind::Text)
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
        let key = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            lock(&to_tool).write_all(b"x").unwrap();
        });
        started.recv().unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(!key.is_finished(), "the key waits for the writer");
        drop(key); // The thread ends after Enter; the test waits for its byte.
        (typed_at, Kind::Text)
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
    assert!(type_line(&writer(tool.clone()), "D1", || false, &mut |n| {
        notes.push(n.to_string())
    }));
    assert_eq!(notes, ["coor wrap: typed: D1"]);
    assert_eq!(*tool.0.lock().unwrap(), b"D1");
}

#[test]
fn the_paste_mode_is_read_while_the_writer_is_locked() {
    let w = writer(Tool::default());
    let mode = || {
        assert!(w.try_lock().is_err(), "the writer must be locked first");
        true
    };
    assert!(type_line(&w, "D1", mode, &mut |_| {}));
}

#[test]
fn a_failed_write_of_the_line_says_so_and_has_no_typed_line() {
    let mut notes = Vec::new();
    assert!(!type_line(&writer(Gone), "D1", || true, &mut |n| notes
        .push(n.to_string())));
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
        type_step(&writer(Gone), &mut d, "D1", || true, t0, &mut note),
        None
    );
    // A part of the line in the field (or all of it) gets no Enter.
    let later = t0 + Duration::from_millis(400);
    assert_eq!(d.step(later, view(Field::Text, "D1")), Step::Wait);
    // A good write gives the time for the Enter step.
    let tool = Tool::default();
    assert_eq!(
        type_step(&writer(tool), &mut d, "D2", || true, later, &mut note),
        Some(later)
    );
    assert!(
        notes.iter().all(|n| n != "coor wrap: typed: D1"),
        "{notes:?}"
    );
}

#[test]
fn a_failed_write_of_enter_says_so() {
    let now = Instant::now();
    match enter(&writer(Gone), Some(now), || (now, Kind::Text)) {
        Enter::Failed(line) => {
            assert!(line.starts_with("coor wrap: "), "{line}");
            assert!(line.contains("Enter"), "{line}");
        }
        other => panic!("{other:?}"),
    }
}
