//! Tests of the check lines of `coor join` (NeoTech/agent-swarm#496): an injected PATH, `/health` answer, machine id and preflight; scratch folders only.

use serde_json::json;

use crate::preflight::Outcome;

use super::*;

fn scratch(name: &str) -> std::path::PathBuf {
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).unwrap();
    let dir = std::env::temp_dir().join(format!(
        "coor-join-checks-{name}-{:x}",
        u64::from_ne_bytes(random)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Make a program file. On Unix only a file with an execute bit is a program.
fn program(dir: &Path, name: &str, run: bool) {
    let file = dir.join(if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    });
    std::fs::write(&file, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if run { 0o755 } else { 0o644 };
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = run;
}

#[test]
fn the_tools_line_names_the_found_and_the_missing_programs() {
    let (a, b) = (scratch("a"), scratch("b"));
    program(&a, "git", true);
    program(&b, "tmux", true);
    std::fs::create_dir_all(b.join("claude")).unwrap();
    #[cfg(unix)]
    program(&a, "gh", false);
    let path = std::env::join_paths([&a, &b]).unwrap();
    assert_eq!(
        tools_line(path.to_str()),
        "tools: found tmux git; not found claude codex gh"
    );
    assert_eq!(
        tools_line(None),
        "tools: found none; not found claude codex tmux git gh"
    );
    for dir in [a, b] {
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn the_version_line_gives_the_self_update_line_for_an_older_coor() {
    let older = version_line("0.1.14", Ok(json!({"version": "0.1.17"})));
    assert_eq!(
        older,
        "version: coor 0.1.14 is older than the broker (v0.1.17); run coor self-update --to v0.1.17"
    );
    let same = version_line("0.1.17", Ok(json!({"version": "0.1.17+abc"})));
    assert!(
        same.contains("the release of the broker (v0.1.17)"),
        "{same}"
    );
    let newer = version_line("0.2.0", Ok(json!({"version": "0.1.17"})));
    assert!(
        newer.contains("no downgrade") && !newer.contains("self-update"),
        "{newer}"
    );
    let dev = version_line("0.1.17", Ok(json!({"version": "0.2.0-dev"})));
    assert!(dev.contains("dev build"), "{dev}");
    let down = version_line(
        "0.1.17",
        Err(CoorError::BrokerUnreachable("no answer".into())),
    );
    assert!(down.contains("cannot read the broker version"), "{down}");
}

#[test]
fn the_host_label_line_shows_the_label_and_writes_nothing() {
    let home = scratch("label");
    let line = host_label_line(&home, &|| None);
    assert!(line.starts_with("host label: none yet"), "{line}");
    let line = host_label_line(&home, &|| Some("0123456789abcdef0123456789abcdef".into()));
    assert!(
        line.starts_with("host label: h-") && line.contains("machine id"),
        "{line}"
    );
    std::fs::write(
        home.join(crate::settings::CONFIG_FILE),
        "[host]\nlabel = \"lab-1\"\n",
    )
    .unwrap();
    let line = host_label_line(&home, &|| None);
    assert!(
        line.starts_with("host label: lab-1 (from [host] label"),
        "{line}"
    );
    std::fs::write(
        home.join(crate::settings::CONFIG_FILE),
        "[host]\nlabel = 3\n",
    )
    .unwrap();
    assert!(host_label_line(&home, &|| None).contains("cannot read it"));
    let names: Vec<_> = std::fs::read_dir(&home).unwrap().collect();
    assert_eq!(names.len(), 1, "only config.toml");
    std::fs::remove_dir_all(home).unwrap();
}

fn no_health(_: &Endpoint) -> Result<Value, CoorError> {
    Err(CoorError::BrokerUnreachable("down".into()))
}

fn no_preflight(_: &Path) -> Result<Outcome, CoorError> {
    Err(CoorError::Config("bad [preflight]".into()))
}

#[test]
fn the_preflight_line_is_one_line_and_names_the_full_check() {
    let home = scratch("preflight");
    let seen = std::cell::RefCell::new(None);
    let preflight = |dir: &Path| {
        *seen.borrow_mut() = Some(dir.to_path_buf());
        Ok(Outcome::wait("low disk", Some(300)))
    };
    let probe = Probe {
        health: &no_health,
        preflight: &preflight,
        machine: &|| None,
    };
    assert_eq!(
        preflight_line(&home, &probe),
        "preflight: WAIT low disk retry=300 (host only: disk, load, memory, swap; the full check: coor preflight --tool <tool>)"
    );
    assert_eq!(seen.borrow().as_deref(), Some(home.as_path()));
    let failing = Probe {
        preflight: &no_preflight,
        ..probe
    };
    let line = preflight_line(&home, &failing);
    assert!(
        line.starts_with("preflight: cannot check the host")
            && line.contains("coor preflight --tool"),
        "{line}"
    );
    std::fs::remove_dir_all(home).unwrap();
}

/// The checks of a join run no `[preflight] binaries` program (given by
/// absolute path) and write no file (`host-usage-*.json`), while scanning
/// `tools:` on `env("PATH")` (#496, #503). Real subprocess `PATH` lookup for
/// planted `claude`/`codex`/`gh` is tested in `tests/join_interactive.rs`.
#[test]
#[cfg(unix)]
fn the_checks_of_a_join_start_no_tool_and_write_no_file() {
    use std::os::unix::fs::PermissionsExt;
    let (home, bin) = (scratch("no-tool-home"), scratch("no-tool-bin"));
    let marker = bin.join("ran");
    for name in ["claude", "codex"] {
        program(&bin, name, true);
    }
    let probe_bin = bin.join("probe-binary");
    std::fs::write(
        &probe_bin,
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&probe_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let config = format!(
        "[preflight]\nbinaries = [\"{}\"]\ngh_login = true\n",
        probe_bin.display()
    );
    std::fs::write(home.join(crate::settings::CONFIG_FILE), config).unwrap();
    let path = bin.to_string_lossy().into_owned();
    let env = |key: &str| match key {
        "PATH" => Some(path.clone()),
        "CLAUDECODE" => Some("1".into()),
        _ => None,
    };
    let mut lines = Vec::new();
    report(&home, "https://127.0.0.1:9", &env, &LIVE, &mut lines);
    let text = String::from_utf8(lines).unwrap();
    assert!(text.contains("tools: found claude codex"), "{text}");
    assert!(
        text.contains("(host only: disk, load, memory, swap; the full check"),
        "{text}"
    );
    assert_eq!(text.matches("preflight:").count(), 1, "{text}");
    assert!(!marker.exists(), "a tool ran: {text}");
    assert_eq!(files(&home), [crate::settings::CONFIG_FILE], "{text}");
    for dir in [home, bin] {
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(unix)]
fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A writer that refuses each write.
struct Broken;

impl Write for Broken {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("closed"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_report_has_one_line_for_each_check_and_never_fails() {
    let home = scratch("report");
    let probe = Probe {
        health: &no_health,
        preflight: &no_preflight,
        machine: &|| None,
    };
    let mut lines = Vec::new();
    report(
        &home,
        "https://broker.example",
        &|_| None,
        &probe,
        &mut lines,
    );
    let text = String::from_utf8(lines).unwrap();
    let starts: Vec<&str> = text.lines().map(|l| l.split(':').next().unwrap()).collect();
    assert_eq!(
        starts,
        ["tools", "version", "host label", "preflight"],
        "{text}"
    );
    report(&home, "not a url", &|_| None, &probe, &mut Broken);
    std::fs::remove_dir_all(home).unwrap();
}
