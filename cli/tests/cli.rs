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
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    let written = std::fs::read_to_string(dir.join(".claude/skills/coor/SKILL.md")).unwrap();
    let shown = run(&["skill", "show"]);
    assert_eq!(String::from_utf8_lossy(&shown.stdout), written);
    assert!(written.starts_with("---\nname: coor\n"), "Claude Code skill front matter");
    let again = run(&["skill", "install"]);
    assert!(String::from_utf8_lossy(&again.stdout).contains("up to date"));
    let _ = std::fs::remove_dir_all(&dir);
}
