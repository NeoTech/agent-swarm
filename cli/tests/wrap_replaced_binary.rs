//! `coor wrap` goes on when the coor file on the disk is replaced, as `coor self-update` does (NeoTech/agent-swarm#697), with the mock broker of tests/common and a fake tool in a pseudo-terminal. On Linux `/proc/self/exe` then ends in ` (deleted)` (proc(5)). Unix only, no network.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![cfg(all(unix, feature = "wrap"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::run::finish;
use common::wrap_fake::{setup, spawn_channel_wrap_at, spawn_wrap_at, wait};

/// Copy the coor binary with `cp`. This process never opens the copy for a
/// write: a child of another test thread could hold that descriptor, and the
/// start of the copy would fail with "text file busy".
fn copy_to(path: &Path) {
    let done = Command::new("cp")
        .args([Path::new(env!("CARGO_BIN_EXE_coor")), path])
        .status()
        .unwrap();
    assert!(done.success());
}

/// The program file of one agent: a copy that the test can replace.
fn own_binary(dir: &Path) -> PathBuf {
    let exe = dir.join("coor-copy");
    copy_to(&exe);
    exe
}

/// Put a new file at `exe`, as an install does: a rename over the old one.
fn replace(exe: &Path) {
    let new = exe.with_extension("new");
    copy_to(&new);
    std::fs::rename(&new, exe).unwrap();
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// The issue: a nudge and a direct message after the replacement.
#[test]
fn a_running_wrap_types_a_nudge_after_its_binary_was_replaced() {
    let (broker, home, dir) = setup("w697a", "10");
    let exe = own_binary(&dir);
    let wrap = spawn_wrap_at(&exe, &home, &dir);
    wait("session started", || dir.join("started").exists());
    wait("monitor connected", || !broker.subscribes().is_empty());

    replace(&exe);
    let log = home.join("wrap").join("monitor.log");
    let got = dir.join("got");
    let failed = || read(&log).contains("preflight WAIT");
    broker.push("boss", "w697a", "DIRECT task after the update");
    wait("the direct message or a failed check", || {
        read(&got).contains("task after the update") || failed()
    });
    assert!(!failed(), "{}", read(&log));
    // The nudge is longer than the field of the fake tool, so the log shows it.
    broker.push("other", "w697a", "REQ: a line that gives a nudge");
    wait("the nudge or a failed check", || {
        read(&log).contains("typed: [coor nudge]") || failed()
    });
    assert!(!failed(), "{}", read(&log));

    std::fs::write(dir.join("stop"), "").unwrap();
    let _ = finish(wrap);
    let _ = std::fs::remove_dir_all(&home);
}

/// A `WAIT` can hold the start for hours. The binary that is replaced in that
/// time is also the channel server that the tool starts.
#[test]
fn a_held_start_goes_on_and_names_the_new_binary_as_channel_server() {
    let (broker, home, dir) = setup("w697b", "96");
    let exe = own_binary(&dir);
    let wrap = spawn_channel_wrap_at(&exe, &home, &dir);
    let log = home.join("wrap").join("monitor.log");
    wait("the start is held", || read(&log).contains("96% used"));

    replace(&exe);
    std::fs::write(dir.join("pct"), "10").unwrap();
    wait("the channel server is ready, or a failed check", || {
        let log = read(&log);
        log.contains("the channel server is ready") || log.contains("cannot run")
    });
    assert!(!read(&log).contains("cannot run"), "{}", read(&log));
    broker.push("boss", "w697b", "DIRECT channel task after the update");
    wait("the task over the channel", || {
        read(&dir.join("events")).contains("channel task after the update")
    });

    std::fs::write(dir.join("stop"), "").unwrap();
    let _ = finish(wrap);
    let _ = std::fs::remove_dir_all(&home);
}

/// The channel client of the fake claude: this test binary is that program.
#[test]
fn fake_claude_channel_client() {
    common::wrap_fake::channel_client();
}
