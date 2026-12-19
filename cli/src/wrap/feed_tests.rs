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
    }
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
