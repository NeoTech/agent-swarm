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
    }
}

fn path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("coor-446-{name}-{}.log", std::process::id()))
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
    let _ = std::fs::remove_file(&path);
    assert_eq!(logged, bytes);
    assert_eq!(rx.try_recv(), Ok(Feed::Action(Action::Nudge)));
}

#[test]
fn a_failed_log_write_is_an_error_and_gives_no_action() {
    let path = path("feed-ro");
    std::fs::write(&path, "").unwrap();
    // A file that is open for read only: each write fails.
    let log = Log(Arc::new(Mutex::new(File::open(&path).unwrap())));
    let (tx, rx) = mpsc::channel();
    let result = sink(log, tx).write_all(&message());
    let _ = std::fs::remove_file(&path);
    assert!(result.is_err(), "the monitor must not move its cursor");
    assert!(rx.try_recv().is_err());
}
