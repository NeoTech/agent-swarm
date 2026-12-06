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

/// NeoTech/agent-swarm#23: `coor --version` prints the rolling version of
/// the build. The Worker manifest has the same base version.
#[test]
fn version_is_the_rolling_version_of_the_build() {
    let out = coor(&["--version"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(text, format!("coor {} (protocol 1)\n", coor::VERSION));
    let base = env!("CARGO_PKG_VERSION");
    match coor::VERSION.strip_prefix(base) {
        // A tagged commit: the manifest version.
        Some("") => {}
        Some(rest) => {
            let (count, commit) = rest
                .strip_prefix("-dev.")
                .and_then(|rest| rest.split_once('+'))
                .expect("<base>-dev.<N>+<commit>");
            assert!(
                !count.is_empty() && count.bytes().all(|b| b.is_ascii_digit()),
                "{count}"
            );
            assert_eq!(commit, coor::COMMIT);
        }
        None => panic!("{} does not start with {base}", coor::VERSION),
    }
    assert!(
        coor::COMMIT == "unknown"
            || (coor::COMMIT.len() == 7 && coor::COMMIT.bytes().all(|b| b.is_ascii_hexdigit())),
        "{}",
        coor::COMMIT
    );
    // With git data, the commit is the one of the source tree.
    let head = Command::new("git")
        .args(["rev-parse", "--verify", "HEAD"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output();
    if let Ok(head) = head
        .as_ref()
        .map(|out| String::from_utf8_lossy(&out.stdout))
    {
        if head.trim().len() >= 7 {
            assert_eq!(coor::COMMIT, &head.trim()[..7]);
        }
    }
    let manifest = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../worker/package.json"),
    )
    .expect("worker/package.json");
    let manifest: serde_json::Value = serde_json::from_str(&manifest).expect("JSON");
    assert_eq!(
        manifest["version"], base,
        "the CLI and the Worker have one base version"
    );
}

#[test]
fn unknown_command_exits_2() {
    let out = coor(&["frobnicate"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown command"));
}

#[test]
fn each_subcommand_is_implemented() {
    // Exit code 3 was "not implemented yet". With `next` (#9) no subcommand is planned.
    for word in [
        "monitor", "send", "install", "admin", "lease", "token", "next", "skill",
    ] {
        let out = coor(&[word, "--help"]);
        assert_eq!(
            out.status.code(),
            Some(0),
            "coor {word} --help: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!String::from_utf8_lossy(&out.stderr).contains("not implemented"));
    }
}

#[test]
fn skill_install_writes_the_skill_file_into_the_current_folder() {
    let dir = std::env::temp_dir().join(format!("coor-skill-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_coor"))
            .args(args)
            .current_dir(&dir)
            .output()
            .expect("run coor binary")
    };
    let out = run(&["skill", "install"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let written = std::fs::read_to_string(dir.join(".claude/skills/coor/SKILL.md")).unwrap();
    let shown = run(&["skill", "show"]);
    assert_eq!(String::from_utf8_lossy(&shown.stdout), written);
    assert!(
        written.starts_with("---\nname: coor\n"),
        "Claude Code skill front matter"
    );
    let again = run(&["skill", "install"]);
    assert!(String::from_utf8_lossy(&again.stdout).contains("up to date"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn default_features_include_console() {
    let manifest: toml::Value = toml::from_str(include_str!("../Cargo.toml")).unwrap();
    let defaults = manifest["features"]["default"].as_array().unwrap();
    assert!(defaults
        .iter()
        .any(|feature| feature.as_str() == Some("console")));
}

#[cfg(feature = "console")]
#[test]
fn console_build_includes_console_help() {
    let home = std::env::temp_dir().join(format!("coor-console-help-{}", std::process::id()));
    let out = Command::new(env!("CARGO_BIN_EXE_coor"))
        .args(["console", "--help"])
        .env("COOR_HOME", &home)
        .env_remove("COOR_WORKER_URL")
        .env_remove("COOR_CHANNEL")
        .env_remove("COOR_AGENT_ID")
        .output()
        .expect("run console help without settings or credentials");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Usage: coor console"));
    assert!(!home.exists(), "help must not create a settings folder");
}

/// NeoTech/agent-swarm#365: `coor help --agent` prints the reference for an
/// agent and needs no settings, no credential and no network.
#[test]
fn help_agent_prints_the_reference() {
    let out = coor(&["help", "--agent"]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.starts_with("# coor command reference for agents"),
        "{text}"
    );
    assert!(text.contains("## coor lease"), "{text}");
    assert!(out.stderr.is_empty());
}
