//! Durable sends against a local mock broker: restart, scope, file protection and nonce retention from issue #20 and docs/protocol.md.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::run::coor;
use common::{write_credentials, Broker};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

fn entries(home: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(home.join("outbox"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect()
}

fn pending(broker: &Broker, home: &Path) -> PathBuf {
    broker.state.drop_posts.store(3, Ordering::SeqCst);
    let failed = coor(home, &["send", "queued message"]);
    assert_eq!(failed.code, Some(6));
    assert!(failed.stdout.is_empty());
    assert!(!failed.stderr.contains(broker.token()));
    let files = entries(home);
    assert_eq!(files.len(), 1);
    files[0].clone()
}

#[test]
fn a_restart_flushes_the_original_nonce_without_a_duplicate() {
    let broker = Broker::start();
    let home = broker.home("worker");
    let path = pending(&broker, &home);
    let entry: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(broker.state.posts.lock().unwrap().len(), 3);
    assert_eq!(broker.state.log.lock().unwrap().len(), 1);

    let flushed = coor(&home, &["send", "--flush"]);
    assert_eq!(flushed.code, Some(0), "{}", flushed.stderr);
    assert_eq!(flushed.seqs(), vec![1]);
    assert!(entries(&home).is_empty());
    let posts = broker.state.posts.lock().unwrap();
    assert_eq!(posts.len(), 4);
    assert!(posts.iter().all(|post| post["nonce"] == entry["nonce"]));
    assert_eq!(broker.state.log.lock().unwrap().len(), 1);
    drop(posts);

    let empty = coor(&home, &["send", "--flush"]);
    assert_eq!(empty.code, Some(0));
    assert!(empty.stdout.is_empty());
    assert_eq!(broker.state.posts.lock().unwrap().len(), 4);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn monitor_flushes_pending_sends_when_it_connects() {
    let broker = Broker::start();
    let home = broker.home("worker");
    pending(&broker, &home);

    let monitored = coor(&home, &["monitor", "--once", "--from", "0", "--all"]);
    assert_eq!(monitored.code, Some(0), "{}", monitored.stderr);
    assert_eq!(monitored.seqs(), vec![1]);
    assert_eq!(broker.state.posts.lock().unwrap().len(), 4);
    assert_eq!(broker.state.log.lock().unwrap().len(), 1);
    assert!(entries(&home).is_empty());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn pending_sends_are_scoped_to_endpoint_channel_and_credential() {
    let broker = Broker::start();
    let home = broker.home("worker");
    pending(&broker, &home);
    // Use a second endpoint with the same generated credential. It must
    // not receive a message queued for the first endpoint.
    let other = Broker::start_at("127.0.0.1:0".parse().unwrap(), broker.token().to_owned());
    let endpoint = coor(&home, &["send", "--flush", "--worker-url", &other.url()]);
    assert_eq!(endpoint.code, Some(0), "{}", endpoint.stderr);
    assert!(other.state.request_lines.lock().unwrap().is_empty());

    let channel = coor(&home, &["send", "--flush", "--channel", "example/other"]);
    assert_eq!(channel.code, Some(0), "{}", channel.stderr);
    assert_eq!(broker.state.posts.lock().unwrap().len(), 3);

    let replacement = coor::message::new_nonce().unwrap();
    broker
        .state
        .agents
        .lock()
        .unwrap()
        .insert(replacement.clone(), "worker".into());
    write_credentials(&home, &format!("token = {replacement:?}\n"), 0o600);
    let credential = coor(&home, &["send", "--flush"]);
    assert_eq!(credential.code, Some(0), "{}", credential.stderr);
    assert_eq!(broker.state.posts.lock().unwrap().len(), 3);
    assert_eq!(entries(&home).len(), 1);

    write_credentials(&home, &format!("token = {:?}\n", broker.token()), 0o600);
    let original = coor(&home, &["send", "--flush"]);
    assert_eq!(original.code, Some(0), "{}", original.stderr);
    assert_eq!(original.seqs(), vec![1]);
    assert!(entries(&home).is_empty());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn outbox_files_are_private_and_hold_no_credential() {
    let broker = Broker::start();
    let home = broker.home("worker");
    pending(&broker, &home);
    for file in std::fs::read_dir(home.join("outbox")).unwrap() {
        let file = file.unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap();
        assert!(!text.contains(broker.token()));
        assert!(!file.file_name().to_string_lossy().contains(broker.token()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(home.join("outbox"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn unsafe_retry_times_preserve_pending_messages_without_another_post() {
    let broker = Broker::start();
    let home = broker.home("worker");
    let path = pending(&broker, &home);
    let mut entry: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let cutoff = 13 * 24 * 60 * 60 * 1000;
    for created in [now - cutoff, now + cutoff] {
        entry["created_ms"] = json!(created);
        std::fs::write(&path, entry.to_string()).unwrap();
        let flush = coor(&home, &["send", "--flush"]);
        assert_eq!(flush.code, Some(2), "{}", flush.stderr);
        assert!(flush.stderr.contains("outside the safe retry window"));
        assert!(path.exists());
        assert_eq!(broker.state.posts.lock().unwrap().len(), 3);
    }
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn another_process_cannot_flush_a_locked_outbox() {
    let broker = Broker::start();
    let home = broker.home("worker");
    pending(&broker, &home);
    let lock_path = std::fs::read_dir(home.join("outbox"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "lock")
        })
        .unwrap();
    let lock = std::fs::File::options()
        .write(true)
        .open(lock_path)
        .unwrap();
    lock.try_lock().unwrap();
    let flush = coor(&home, &["send", "--flush"]);
    assert_eq!(flush.code, Some(1));
    assert!(flush.stderr.contains("another command uses this outbox"));
    assert_eq!(broker.state.posts.lock().unwrap().len(), 3);
    assert_eq!(entries(&home).len(), 1);
    drop(lock);
    let flushed = coor(&home, &["send", "--flush"]);
    assert_eq!(flushed.code, Some(0), "{}", flushed.stderr);
    assert!(entries(&home).is_empty());
    std::fs::remove_dir_all(home).unwrap();
}
