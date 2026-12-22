//! End-to-end test of #546 with the mock broker of tests/common: a `coor wrap` start that fails after the monitor start (a plain file in place of the Codex rules folder) does not move the cursor past a message that no tool got, so the next start replays it. Unix only, no network.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![cfg(all(unix, feature = "wrap"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use common::run::{coor, coor_command, finish, seqs_of, Run};
use common::Broker;

/// A fake `codex` for the rule check of the deny policy: it refuses each
/// command, as `codex execpolicy check` does for a forbidden prefix.
const FAKE_CODEX: &str = "#!/bin/sh\necho '{\"decision\":\"forbidden\"}'\n";

/// Run `coor wrap --tool codex -- sleep <seconds>` to its end.
fn wrap(home: &Path, bin: &Path, codex_home: &Path, seconds: &str) -> Run {
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut command = coor_command(home, &["wrap", "--tool", "codex", "--", "sleep", seconds]);
    command.env("PATH", path).env("CODEX_HOME", codex_home);
    finish(command.spawn().unwrap())
}

/// A settings folder with no preflight at the start (#541). These tests check
/// the steps after it, and their Codex folder has no session file: that is a
/// `WAIT usage unknown`, which holds the start.
fn home_of(broker: &Broker, agent: &str) -> PathBuf {
    let home = broker.home(agent);
    let config = home.join("config.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, format!("{text}\n[wrap]\npreflight = false\n")).unwrap();
    home
}

fn log_text(home: &Path) -> String {
    std::fs::read_to_string(home.join("wrap").join("monitor.log")).unwrap_or_default()
}

#[test]
fn a_start_that_fails_after_the_monitor_start_moves_no_cursor_and_the_next_start_replays() {
    let broker = Broker::start();
    let home = home_of(&broker, "w546");
    let config = std::fs::read_to_string(home.join("config.toml")).unwrap();
    let bin = home.join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(bin.join("codex"), FAKE_CODEX).unwrap();
    std::fs::set_permissions(bin.join("codex"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let codex_home = home.join("codex");
    let rules = codex_home.join("rules");

    // 1. A start with the baseline: it writes the rule file and sets the cursor.
    let first = wrap(&home, &bin, &codex_home, "1");
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    assert_eq!(std::fs::read_dir(&rules).unwrap().count(), 1);

    // 2. No rule now, and a plain file has the place of the rules folder: the
    //    commit cannot remove the old rule file, after the monitor start. This
    //    fails for root also, which a read-only folder does not stop.
    std::fs::write(
        home.join("config.toml"),
        format!("{config}\n[wrap.deny]\nbaseline = false\n"),
    )
    .unwrap();
    let kept = codex_home.join("rules-kept");
    std::fs::rename(&rules, &kept).unwrap();
    std::fs::write(&rules, "").unwrap();
    let seq = broker.push("boss", "w546", "hello 546");
    let failed = wrap(&home, &bin, &codex_home, "1");
    std::fs::remove_file(&rules).unwrap();
    std::fs::rename(&kept, &rules).unwrap();
    assert_ne!(failed.code, Some(0), "{}", failed.stderr);
    assert!(
        failed.stderr.contains("cannot remove the old deny rules"),
        "{}",
        failed.stderr
    );
    assert!(
        !log_text(&home).contains("hello 546"),
        "no tool got the message {seq}, so the failed start must not take it: {}",
        log_text(&home)
    );

    // 3. The next start that runs the tool gets the message.
    let next = wrap(&home, &bin, &codex_home, "2");
    let log = log_text(&home);
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!(next.code, Some(0), "{}", next.stderr);
    assert_eq!(log.matches("hello 546").count(), 1, "{log}");
}

const CURSOR: &str = "cursor-neotech.camcraft";

/// Run a start that fails at the commit of the deny rules, after the monitor
/// start: a plain file has the place of the Codex rules folder.
fn failed_start(home: &Path) {
    let config = std::fs::read_to_string(home.join("config.toml")).unwrap();
    std::fs::write(
        home.join("config.toml"),
        format!("{config}\n[wrap.deny]\nbaseline = false\n"),
    )
    .unwrap();
    let codex_home = home.join("codex");
    std::fs::create_dir(&codex_home).unwrap();
    std::fs::write(codex_home.join("rules"), "").unwrap();
    let failed = wrap(home, &home.join("bin"), &codex_home, "1");
    assert_ne!(failed.code, Some(0), "{}", failed.stderr);
    assert!(
        failed.stderr.contains("cannot remove the old deny rules"),
        "{}",
        failed.stderr
    );
}

/// Triage of PR 558: the jump over a long backlog moved the cursor before the
/// first message line, so the start gate did not stop it.
#[test]
fn a_failed_start_with_a_long_backlog_moves_no_cursor() {
    let broker = Broker::start();
    broker.state.max_backlog.store(100, Ordering::SeqCst);
    // More than one catch-up page (500): the monitor of the wrap jumps.
    for n in 1..=501 {
        broker.push("boss", "w558", &format!("message {n}"));
    }
    let home = home_of(&broker, "w558");
    std::fs::write(home.join(CURSOR), "0\n").unwrap();
    failed_start(&home);
    let cursor = std::fs::read_to_string(home.join(CURSOR)).unwrap();
    let next = coor(&home, &["monitor", "--once"]);
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!(cursor.trim(), "0");
    assert_eq!(seqs_of(&next.stdout), [1], "{}", next.stderr);
}

/// Triage of PR 558: a start with no cursor saved the newest position, and a
/// message to a different agent moved the cursor, both with no message line.
#[test]
fn a_failed_start_saves_no_first_cursor_and_passes_no_message_of_another_agent() {
    let broker = Broker::start();
    broker.push("boss", "someone-else", "not for w558");
    let fresh = home_of(&broker, "w558");
    failed_start(&fresh);
    let first = std::fs::read_to_string(fresh.join(CURSOR)).unwrap_or_default();
    let old = home_of(&broker, "w558");
    std::fs::write(old.join(CURSOR), "0\n").unwrap();
    failed_start(&old);
    let passed = std::fs::read_to_string(old.join(CURSOR)).unwrap();
    let _ = std::fs::remove_dir_all(&fresh);
    let _ = std::fs::remove_dir_all(&old);
    assert_eq!(first.trim(), "", "no cursor before the tool runs");
    assert_eq!(passed.trim(), "0");
}
