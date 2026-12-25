//! Durable sends against a local mock broker: restart, scope, file protection and nonce retention from issue #20 and docs/protocol.md.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::run::{coor, hold_lock};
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
    common::run::credentials_for(&home, &other.url());
    let endpoint = coor(&home, &["send", "--flush", "--worker-url", &other.url()]);
    assert_eq!(endpoint.code, Some(0), "{}", endpoint.stderr);
    assert!(other.state.request_lines.lock().unwrap().is_empty());

    common::run::credentials_for(&home, &broker.url());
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
    // An explicit hold and release: a plain drop can leave the lock with a
    // process that a different test starts at the same time (#223).
    let lock = hold_lock(&lock_path);
    let flush = coor(&home, &["send", "--flush"]);
    assert_eq!(flush.code, Some(1));
    assert!(flush.stderr.contains("another command uses this outbox"));
    assert_eq!(broker.state.posts.lock().unwrap().len(), 3);
    assert_eq!(entries(&home).len(), 1);
    // The copy stands for a process of a different test that has not
    // reached its exec yet.
    let copy = lock.copy();
    lock.release();
    let flushed = coor(&home, &["send", "--flush"]);
    drop(copy);
    assert_eq!(flushed.code, Some(0), "{}", flushed.stderr);
    assert!(entries(&home).is_empty());
    std::fs::remove_dir_all(home).unwrap();
}

fn queue_later(path: &Path) -> String {
    let mut entry: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let old_nonce = entry["nonce"].as_str().unwrap().to_owned();
    let nonce = coor::message::new_nonce().unwrap();
    entry["nonce"] = json!(nonce);
    entry["body"] = json!("later message");
    entry["created_ms"] = json!(entry["created_ms"].as_u64().unwrap() + 1);
    let filename = path
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .replace(&old_nonce, &nonce);
    coor::install::secret_file::write_new_private(
        &path.with_file_name(filename),
        &entry.to_string(),
    )
    .unwrap();
    nonce
}

fn check_later_delivered_once(broker: &Broker, home: &Path, path: &Path, nonce: &str) {
    let flush = coor(home, &["send", "--flush"]);
    assert_eq!(flush.code, Some(1), "{}", flush.stderr);
    assert_eq!(flush.seqs(), vec![2]);
    assert!(flush.stderr.contains("refused"), "{}", flush.stderr);
    assert!(entries(home).is_empty());
    assert!(!path.exists());
    assert!(path.with_extension("refused").exists());
    let again = coor(home, &["send", "--flush"]);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    assert!(again.stdout.is_empty());
    assert_eq!(broker.state.log.lock().unwrap().len(), 2);
    assert_eq!(
        broker
            .state
            .posts
            .lock()
            .unwrap()
            .iter()
            .filter(|post| post["nonce"] == nonce)
            .count(),
        1
    );
}

#[test]
fn a_permanent_refusal_does_not_block_later_pending_sends() {
    let broker = Broker::start();
    let home = broker.home("worker");
    let path = pending(&broker, &home);
    let entry: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    broker
        .state
        .refused_nonces
        .lock()
        .unwrap()
        .insert(entry["nonce"].as_str().unwrap().into());
    let nonce = queue_later(&path);
    check_later_delivered_once(&broker, &home, &path, &nonce);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_confirmation_mismatch_does_not_block_later_pending_sends() {
    let broker = Broker::start();
    let home = broker.home("worker");
    let path = pending(&broker, &home);
    let nonce = queue_later(&path);
    let mut entry: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    entry["body"] = json!("different message for an existing nonce");
    std::fs::write(&path, entry.to_string()).unwrap();
    check_later_delivered_once(&broker, &home, &path, &nonce);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_concurrent_send_waits_for_a_brief_outbox_lock() {
    let broker = Broker::start();
    let home = broker.home("worker");
    pending(&broker, &home);
    let lock_path = std::fs::read_dir(home.join("outbox"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "lock"))
        .unwrap();
    let lock = hold_lock(&lock_path);
    let child = common::run::coor_command(&home, &["send", "concurrent message"])
        .spawn()
        .unwrap();
    // The result does not depend on this pause. A child that tries the lock
    // in the pause waits for the release; a slower child finds the lock free.
    // One limit: `Outbox::open` starts its 2 s timer when it first tries the
    // lock. If this thread stalls for more than 2 s after that point and
    // before `release`, the child stops its retry loop and fails.
    // The release is explicit, so it ends the lock at once, also when a
    // process of a different test has a copy of the descriptor (#223).
    std::thread::sleep(std::time::Duration::from_millis(200));
    let copy = lock.copy();
    lock.release();
    let sent = common::run::finish(child);
    drop(copy);
    assert_eq!(sent.code, Some(0), "{}", sent.stderr);
    assert_eq!(broker.state.log.lock().unwrap().len(), 2);
    assert!(entries(&home).is_empty());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn an_immediate_refusal_is_preserved_without_automatic_retry() {
    let broker = Broker::start();
    let home = broker.home("worker");
    let nonce = coor::message::new_nonce().unwrap();
    broker
        .state
        .refused_nonces
        .lock()
        .unwrap()
        .insert(nonce.clone());
    let sent = coor(&home, &["send", "refused message", "--nonce", &nonce]);
    assert_eq!(sent.code, Some(1), "{}", sent.stderr);
    assert!(sent.stderr.contains("refused"));
    assert!(entries(&home).is_empty());
    assert_eq!(
        std::fs::read_dir(home.join("outbox"))
            .unwrap()
            .filter(|entry| entry
                .as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|ext| ext == "refused"))
            .count(),
        1
    );
    let flushed = coor(&home, &["send", "--flush"]);
    assert_eq!(flushed.code, Some(0), "{}", flushed.stderr);
    let reused = coor(&home, &["send", "refused message", "--nonce", &nonce]);
    assert_eq!(reused.code, Some(2));
    assert_eq!(broker.state.posts.lock().unwrap().len(), 1);
    assert!(broker.state.log.lock().unwrap().is_empty());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn monitor_checks_progress_past_a_refused_pending_send() {
    let broker = Broker::start();
    let home = broker.home("worker");
    let path = pending(&broker, &home);
    let entry: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    broker
        .state
        .refused_nonces
        .lock()
        .unwrap()
        .insert(entry["nonce"].as_str().unwrap().into());
    let nonce = queue_later(&path);
    let first = coor(&home, &["monitor", "--once", "--from", "0", "--all"]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    assert!(path.with_extension("refused").exists());
    assert_eq!(entries(&home).len(), 1);
    let second = coor(&home, &["monitor", "--once", "--from", "0", "--all"]);
    assert_eq!(second.code, Some(0), "{}", second.stderr);
    assert!(entries(&home).is_empty());
    assert_eq!(broker.state.log.lock().unwrap().len(), 2);
    assert_eq!(
        broker
            .state
            .posts
            .lock()
            .unwrap()
            .iter()
            .filter(|post| post["nonce"] == nonce)
            .count(),
        1
    );
    std::fs::remove_dir_all(home).unwrap();
}
