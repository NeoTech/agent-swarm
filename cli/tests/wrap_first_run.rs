//! End-to-end tests of the first start of `codex` under `coor wrap` (NeoTech/agent-swarm#541): a Codex folder with no session file starts and gets its first task, and a broken session file holds both. The mock broker of tests/common and a fake tool in a pseudo-terminal. Unix only, no network.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![cfg(all(unix, feature = "wrap"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use common::run::{coor_command, finish};
use common::tied::Started;
use common::wrap_fake::{setup, wait};
use common::Broker;

const NOT_KNOWN: &str = "coor wrap: the usage of codex is not known yet";
const WAITS: &str = "coor wrap: preflight WAIT usage unknown: no rate_limits";

/// The usage check of codex tries again after 1 s, and the fake tool has the
/// input line of the fake claude.
const CONFIG: &str = r#"
[preflight.usage.codex]
retry = 1
[wrap.tool.codex]
prompt = "❯"
framed = true
"#;

/// A fake `codex` for the rule check of the deny policy.
const FAKE_CODEX: &str = "#!/bin/sh\necho '{\"decision\":\"forbidden\"}'\n";

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn setup_codex(agent: &str) -> (Broker, PathBuf, PathBuf) {
    let (broker, home, dir) = setup(agent, "10");
    let path = home.join("config.toml");
    std::fs::write(&path, read(&path) + CONFIG).unwrap();
    let codex = dir.join("codex");
    std::fs::write(&codex, FAKE_CODEX).unwrap();
    std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755)).unwrap();
    (broker, home, dir)
}

fn codex_command(home: &Path, dir: &Path, words: &[&str]) -> Command {
    let mut command = coor_command(home, words);
    let path = std::env::var("PATH").unwrap_or_default();
    command
        .env("PATH", format!("{}:{path}", dir.display()))
        .env("CODEX_HOME", dir.join("codex-home"));
    command
}

fn spawn(home: &Path, dir: &Path) -> Started {
    let script = dir.join("start_tool.sh");
    let words = ["wrap", "--tool", "codex", "--", "sh"];
    let paths = [script.to_str().unwrap(), dir.to_str().unwrap()];
    codex_command(home, dir, &[&words[..], &paths[..]].concat())
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
        .into()
}

/// Write a session file with no usage that coor can read.
fn break_session(dir: &Path) {
    let day = dir.join("codex-home/sessions/2026/12/03");
    std::fs::create_dir_all(&day).unwrap();
    std::fs::write(day.join("rollout-a.jsonl"), "{\"rate_limits\": broken\n").unwrap();
}

#[test]
fn a_new_codex_folder_starts_and_gets_its_first_task_and_then_the_normal_rule_applies() {
    let (broker, home, dir) = setup_codex("w541j");
    // A plain preflight keeps its result.
    let mut plain = codex_command(&home, &dir, &["preflight", "--tool", "codex"]);
    let plain = finish(plain.spawn().unwrap());
    assert_eq!(plain.code, Some(20), "{}", plain.stderr);
    assert_eq!(
        plain.stdout,
        "WAIT usage unknown: no codex session file retry=1\n"
    );

    let wrap = spawn(&home, &dir);
    let log = home.join("wrap").join("monitor.log");
    wait("session started", || dir.join("started").exists());
    wait("monitor connected", || !broker.subscribes().is_empty());
    assert_eq!(read(&log).matches(NOT_KNOWN).count(), 1, "{}", read(&log));
    broker.push("boss", "w541j", "DIRECT first task");
    wait("the first task", || {
        read(&dir.join("got")).contains("first task")
    });

    // The first session file exists now, and coor cannot read its usage.
    break_session(&dir);
    broker.push("boss", "w541j", "DIRECT second task");
    wait("the second task waits", || read(&log).contains(WAITS));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!read(&dir.join("got")).contains("second task"));

    std::fs::write(dir.join("stop"), "").unwrap();
    let run = finish(wrap);
    assert_eq!(run.stderr.matches(NOT_KNOWN).count(), 1, "{}", run.stderr);
    assert!(!run.stderr.contains("start is held"), "{}", run.stderr);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_broken_session_file_holds_the_start() {
    let (broker, home, dir) = setup_codex("w541k");
    break_session(&dir);
    let mut wrap = spawn(&home, &dir);
    let log = home.join("wrap").join("monitor.log");
    // Two tries: the hold is not only the first one.
    wait("two waits", || read(&log).matches(WAITS).count() >= 2);
    let _ = wrap.kill();
    let run = finish(wrap);
    assert!(run.stderr.contains("the start is held"), "{}", run.stderr);
    assert!(!read(&log).contains(NOT_KNOWN), "{}", read(&log));
    assert!(!dir.join("started").exists(), "the tool started");
    assert!(broker.subscribes().is_empty());
    let _ = std::fs::remove_dir_all(&home);
}

/// Issue #579: a start from the shell of a different tool. `CLAUDECODE` says
/// nothing about the tool that coor starts.
#[test]
fn a_start_from_the_shell_of_a_different_tool_does_not_wait() {
    let (_broker, home, dir) = setup_codex("w579a");
    let script = dir.join("start_tool.sh");
    let words = ["wrap", "--tool", "codex", "--", "sh"];
    let paths = [script.to_str().unwrap(), dir.to_str().unwrap()];
    let wrap = codex_command(&home, &dir, &[&words[..], &paths[..]].concat())
        .env("CLAUDECODE", "1")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    wait("session started", || dir.join("started").exists());
    std::fs::write(dir.join("stop"), "").unwrap();
    let run = finish(wrap);
    assert!(!run.stderr.contains("WAIT"), "{}", run.stderr);
    let _ = std::fs::remove_dir_all(&home);
}
