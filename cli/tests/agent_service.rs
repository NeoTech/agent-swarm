//! `coor agent service` of NeoTech/agent-swarm#331 through the binary: `--dry-run` prints the unit and changes nothing; Windows is refused. The install, check and remove calls are tested with a fake service manager in src/agent/service_tests.rs.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn dry_run_prints_the_unit_of_this_host_and_writes_nothing() {
    let dir = std::env::temp_dir().join(format!("coor-service-dry-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("agents/bot")).unwrap();
    let dir = std::fs::canonicalize(dir).unwrap();
    std::fs::write(dir.join("agents/bot/agent.env"), "AGENT=bot\nTOOL=codex\n").unwrap();
    let agents = dir.join("agents").display().to_string();
    let result = common::run::coor(
        &dir.join("home"),
        &[
            "agent",
            "service",
            "install",
            "bot",
            "--dry-run",
            "--agents-dir",
            &agents,
        ],
    );
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    let unit = if cfg!(target_os = "linux") {
        format!("agent run bot --agents-dir {agents}\n")
    } else {
        format!(
            "<string>bot</string>\n    <string>--agents-dir</string>\n    <string>{agents}</string>"
        )
    };
    assert!(result.stdout.contains("dry run"), "{}", result.stdout);
    assert!(result.stdout.contains(&unit), "{}", result.stdout);
    // Only the agent folder exists: no unit folder, no log.
    let names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("agents")]);
    assert!(!dir.join("agents/bot/service.log").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(windows)]
#[test]
fn agent_service_is_refused_on_windows() {
    let home = std::env::temp_dir();
    let result = common::run::coor(&home, &["agent", "service", "install", "bot"]);
    assert_eq!(result.code, Some(2));
    assert!(
        result.stderr.contains("not supported on Windows"),
        "{}",
        result.stderr
    );
}
