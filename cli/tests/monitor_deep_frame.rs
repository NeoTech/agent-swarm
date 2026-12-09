//! The serde_json floor of NeoTech/agent-swarm#376 (RUSTSEC-2026-0649, RUSTSEC-2026-0650) and a deeply nested stream frame against the `coor monitor` binary (the degenerate-input rule of AGENTS.md; the parser's nesting limit rejects it, so it is not a regression test for the advisory).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::run::{coor_command, finish};
use common::{wait_for, Broker};

/// 20 000 levels: far past the nesting limit of the parser (128), and the
/// object frame (6 bytes for each level) still fits in the 128 KiB frame
/// limit of the stream, so the parser and not the size check sees it.
const DEPTH: usize = 20_000;

/// The first serde_json version without RUSTSEC-2026-0649 and RUSTSEC-2026-0650.
const FIXED: [u64; 3] = [1, 0, 157];

fn version(text: &str) -> [u64; 3] {
    let parts: Vec<u64> = text.split('.').map(|p| p.parse().unwrap()).collect();
    [parts[0], parts[1], parts[2]]
}

#[test]
fn the_manifest_and_the_lockfile_keep_the_fixed_serde_json() {
    let manifest: toml::Table = toml::from_str(include_str!("../Cargo.toml")).unwrap();
    let wanted = manifest["dependencies"]["serde_json"].as_str().unwrap();
    assert!(
        version(wanted) >= FIXED,
        "cli/Cargo.toml asks for serde_json {wanted}"
    );
    let lock: toml::Table = toml::from_str(include_str!("../../Cargo.lock")).unwrap();
    let locked: Vec<[u64; 3]> = lock["package"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["name"].as_str() == Some("serde_json"))
        .map(|p| version(p["version"].as_str().unwrap()))
        .collect();
    assert!(!locked.is_empty(), "Cargo.lock has no serde_json");
    for found in locked {
        assert!(found >= FIXED, "Cargo.lock has serde_json {found:?}");
    }
}

#[test]
fn a_deeply_nested_frame_is_dropped_and_the_monitor_continues() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    broker.state.raw_frames.lock().unwrap().extend([
        "[".repeat(DEPTH) + &"]".repeat(DEPTH),
        "{\"a\":".repeat(DEPTH) + "1" + &"}".repeat(DEPTH),
    ]);
    let child = coor_command(&home, &["monitor", "--once"]).spawn().unwrap();
    wait_for("subscribe", || !broker.subscribes().is_empty());
    broker.push("a1", "all", "after the deep frames");
    let run = finish(child);
    assert_eq!(run.code, Some(0), "no crash: {}", run.stderr);
    assert_eq!(run.seqs(), vec![1], "the next good message is printed");
    assert_eq!(
        run.stderr.matches("not JSON").count(),
        2,
        "one diagnostic for each deep frame: {}",
        run.stderr
    );
    assert!(
        run.stderr.len() < 1000,
        "the diagnostic does not repeat the frame"
    );
}
