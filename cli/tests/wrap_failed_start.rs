//! End-to-end test of #546 with the mock broker of tests/common: a `coor wrap` start that fails after the monitor start (a plain file in place of the Codex rules folder) does not move the cursor past a message that no tool got, so the next start replays it. Unix only, no network.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![cfg(all(unix, feature = "wrap"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::run::{coor_command, finish, Run};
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

fn log_text(home: &Path) -> String {
    std::fs::read_to_string(home.join("wrap").join("monitor.log")).unwrap_or_default()
}

#[test]
fn a_start_that_fails_after_the_monitor_start_moves_no_cursor_and_the_next_start_replays() {
    let broker = Broker::start();
    let home = broker.home("w546");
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
