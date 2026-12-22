//! Tests of the log and the action of one monitor line in `coor wrap` (feed.rs, NeoTech/agent-swarm#446); the cursor rule is from docs/protocol.md, section 8.
use super::*;

fn message() -> Vec<u8> {
    let line =
        serde_json::json!({"v":1,"seq":4,"from":"bob","to":"alice","kind":"msg","body":"hi"});
    format!("{line}\n").into_bytes()
}

fn sink(log: Log, tx: Sender<Feed>) -> Sink {
    Sink {
        buf: Vec::new(),
        log,
        tx,
        me: Some(Receiver {
            agent_id: "alice".into(),
            ..Receiver::default()
        }),
        envelope: false,
        gate: None,
    }
}

/// A sink behind a start gate (#546), and the opener of the gate.
fn gated(log: Log, tx: Sender<Feed>) -> (Sink, Opener) {
    let gate: GateState = Arc::new((Mutex::new(None), Condvar::new()));
    let opener = Opener(Arc::clone(&gate));
    let mut sink = sink(log, tx);
    sink.gate = Some(gate);
    (sink, opener)
}

#[test]
fn a_failed_start_closes_the_gate_and_the_line_is_an_error_with_no_log_and_no_action() {
    let path = path("gate-closed");
    let (tx, rx) = mpsc::channel();
    let (mut sink, opener) = gated(Log::open(&path).unwrap(), tx);
    // The wrap returns an error before the tool runs: the opener is dropped.
    drop(opener);
    let result = sink.write_all(&message());
    let logged = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
    assert!(result.is_err(), "the monitor must not move its cursor");
    assert!(logged.is_empty(), "the next start logs the line");
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_line_waits_for_the_start_and_goes_on_when_the_tool_runs() {
    let path = path("gate-open");
    let (tx, rx) = mpsc::channel();
    let (mut sink, opener) = gated(Log::open(&path).unwrap(), tx);
    let writer = std::thread::spawn(move || sink.write_all(&message()).is_ok());
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(!writer.is_finished(), "the line waits for the start");
    assert!(std::fs::read(&path).unwrap().is_empty());
    opener.open();
    let written = writer.join().unwrap();
    let logged = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
    assert!(written);
    assert_eq!(logged, message());
    assert_eq!(rx.try_recv(), Ok(Feed::Action(Action::Nudge)));
}

#[test]
fn an_open_gate_stays_open_after_the_drop_of_the_opener() {
    let path = path("gate-stays");
    let (tx, rx) = mpsc::channel();
    let (mut sink, opener) = gated(Log::open(&path).unwrap(), tx);
    // `open` takes the opener: its drop must not close the gate again.
    opener.open();
    let result = sink.write_all(&message());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
    assert!(result.is_ok());
    assert_eq!(rx.try_recv(), Ok(Feed::Action(Action::Nudge)));
}

/// A log in its own folder: `Log::open` refuses a folder of another user,
/// and the system temp folder can belong to root (#452).
fn path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir()
        .join(format!("coor-446-{name}-{}", std::process::id()))
        .join("monitor.log")
}

#[test]
fn a_line_is_in_the_log_before_the_write_returns_and_gives_its_action() {
    let path = path("feed");
    let (tx, rx) = mpsc::channel();
    let mut sink = sink(Log::open(&path).unwrap(), tx);
    let bytes = message();
    // A part of a line gives nothing.
    sink.write_all(&bytes[..10]).unwrap();
    assert!(rx.try_recv().is_err());
    sink.write_all(&bytes[10..]).unwrap();
    let logged = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
    assert_eq!(logged, bytes);
    assert_eq!(rx.try_recv(), Ok(Feed::Action(Action::Nudge)));
}

#[test]
fn a_failed_log_write_is_an_error_and_gives_no_action() {
    let path = path("feed-ro");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "").unwrap();
    // A file that is open for read only: each write fails.
    let log = Log(Arc::new(Mutex::new(File::open(&path).unwrap())));
    let (tx, rx) = mpsc::channel();
    let result = sink(log, tx).write_all(&message());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
    assert!(result.is_err(), "the monitor must not move its cursor");
    assert!(rx.try_recv().is_err());
}

#[cfg(unix)]
#[test]
fn the_log_of_wrap_is_private_and_a_link_at_its_path_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let path = path("private");
    Log::open(&path).unwrap();
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    assert_eq!(mode(&path), 0o600);
    std::fs::remove_file(&path).unwrap();
    let other = path.with_file_name("other");
    std::fs::write(&other, "").unwrap();
    std::os::unix::fs::symlink(&other, &path).unwrap();
    let result = Log::open(&path);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
    assert!(result.is_err(), "wrap must not append through a link");
}
