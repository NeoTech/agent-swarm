//! End-to-end checks of the coor binary exit codes and output; behaviour from docs/protocol.md and NeoTech/agent-swarm#11 (Research 3/7).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::process::Command;

fn coor(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_coor"))
        .args(args)
        .output()
        .expect("run coor binary")
}

#[test]
fn version_prints_protocol() {
    let out = coor(&["--version"]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with("coor "), "{text}");
    assert!(text.contains("protocol 1"), "{text}");
}

#[test]
fn unknown_command_exits_2() {
    let out = coor(&["frobnicate"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown command"));
}

#[test]
fn planned_command_exits_3_and_names_issue() {
    let out = coor(&["install"]);
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out.stderr).contains("NeoTech/agent-swarm#4"));
}
