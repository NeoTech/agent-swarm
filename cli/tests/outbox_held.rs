//! Pending sends that a flush does not send (NeoTech/agent-swarm#652): they do not stop the younger ones, and `coor doctor` counts them; retry window of docs/decisions/20-recovery.md, against a local mock broker.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

use common::run::coor;
use common::{write_credentials, Broker};
use serde_json::{json, Value};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

fn files(home: &Path, extension: &str) -> Vec<PathBuf> {
    std::fs::read_dir(home.join("outbox"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == extension))
        .collect()
}

/// A send that the broker did not confirm: one file in the outbox.
fn pending(broker: &Broker, home: &Path) -> PathBuf {
    broker.state.drop_posts.store(3, Ordering::SeqCst);
    let failed = coor(home, &["send", "first message"]);
    assert_eq!(failed.code, Some(6), "{}", failed.stderr);
    broker.state.posts.lock().unwrap().clear();
    files(home, "json").remove(0)
}

/// A copy of the entry with its own nonce, body and time.
fn copy(path: &Path, body: &str, created_ms: u64) -> PathBuf {
    let mut entry: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let old = entry["nonce"].as_str().unwrap().to_owned();
    let nonce = coor::message::new_nonce().unwrap();
    entry["nonce"] = json!(nonce);
    entry["body"] = json!(body);
    entry["created_ms"] = json!(created_ms);
    let name = path.file_name().unwrap().to_str().unwrap();
    let new = path.with_file_name(name.replace(&old, &nonce));
    coor::install::secret_file::write_new_private(&new, &entry.to_string()).unwrap();
    new
}

fn now_ms() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    now.as_millis() as u64
}

fn sent(broker: &Broker) -> Vec<String> {
    let posts = broker.state.posts.lock().unwrap();
    posts
        .iter()
        .map(|post| post["body"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn an_entry_outside_the_retry_window_does_not_stop_the_other_entries() {
    let broker = Broker::start();
    let home = broker.home("worker");
    let first = pending(&broker, &home);
    let now = now_ms();
    let old = copy(&first, "too old", now - 14 * DAY_MS);
    let future = copy(&first, "from a wrong clock", now + DAY_MS);

    let flush = coor(&home, &["send", "--flush"]);
    assert_eq!(sent(&broker), ["first message"], "{}", flush.stderr);
    // The entries that stay are an error that the caller sees, and their files stay.
    assert_eq!(flush.code, Some(2), "{}", flush.stderr);
    assert!(flush.stderr.contains("outside the safe retry window"));
    assert!(!first.exists() && old.exists() && future.exists());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn the_monitor_sends_the_entry_behind_one_that_is_too_old() {
    let broker = Broker::start();
    let home = broker.home("worker");
    let first = pending(&broker, &home);
    let old = copy(&first, "too old", now_ms() - 14 * DAY_MS);
    // The monitor sends one entry in each check: the old one must not take the place.
    let monitor = coor(&home, &["monitor", "--once", "--from", "0", "--all"]);
    assert_eq!(monitor.code, Some(0), "{}", monitor.stderr);
    assert_eq!(sent(&broker), ["first message"]);
    assert!(!first.exists() && old.exists());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn doctor_counts_the_pending_sends_and_sends_nothing() {
    let broker = Broker::start();
    let home = broker.home("worker");
    let clean = coor(&home, &["doctor"]);
    assert!(!clean.stderr.contains("outbox"), "{}", clean.stderr);

    let first = pending(&broker, &home);
    copy(&first, "too old", now_ms() - 14 * DAY_MS);
    let refused = copy(&first, "refused", now_ms());
    std::fs::rename(&refused, refused.with_extension("refused")).unwrap();
    let doctor = coor(&home, &["doctor"]);
    assert_eq!(doctor.code, Some(0), "{}", doctor.stderr);
    for part in [
        "1 waits for a retry",
        "1 is outside the retry window",
        "1 was refused",
    ] {
        assert!(doctor.stderr.contains(part), "{part}: {}", doctor.stderr);
    }

    // After a new token the old entries have a different queue: only the count shows them.
    let replacement = coor::message::new_nonce().unwrap();
    let mut agents = broker.state.agents.lock().unwrap();
    agents.insert(replacement.clone(), "worker".into());
    drop(agents);
    write_credentials(&home, &format!("token = {replacement:?}\n"), 0o600);
    let renewed = coor(&home, &["doctor"]);
    assert_eq!(renewed.code, Some(0), "{}", renewed.stderr);
    let part = "1 was refused, 2 are of a different token, channel or broker";
    assert!(renewed.stderr.contains(part), "{}", renewed.stderr);
    assert!(!renewed.stderr.contains(&replacement));
    assert!(sent(&broker).is_empty());
    std::fs::remove_dir_all(home).unwrap();
}
