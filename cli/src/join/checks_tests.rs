//! Tests of the check lines of `coor join` (NeoTech/agent-swarm#496): an injected PATH, `/health` answer, machine id and preflight; scratch folders only.

use serde_json::json;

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

fn no_preflight(_: &[String], _: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    Err(CoorError::Config("bad [preflight]".into()))
}

#[test]
fn the_preflight_line_sends_no_report_and_a_failure_is_a_line() {
    let home = scratch("preflight");
    let seen = std::cell::RefCell::new(Vec::new());
    let preflight = |words: &[String], _: &dyn Fn(&str) -> Option<String>| {
        *seen.borrow_mut() = words.to_vec();
        Ok("WAIT disk retry=60".to_string())
    };
    let probe = Probe {
        health: &no_health,
        preflight: &preflight,
        machine: &|| None,
    };
    assert_eq!(
        preflight_line(&home, &|_| None, &probe),
        "preflight: WAIT disk retry=60"
    );
    let words = seen.borrow().clone();
    assert_eq!(words[0], "--no-report");
    assert_eq!(
        words[1..],
        ["--home".to_string(), home.to_string_lossy().into_owned()]
    );
    let failing = Probe {
        preflight: &no_preflight,
        ..probe
    };
    let line = preflight_line(&home, &|_| None, &failing);
    assert!(line.starts_with("preflight: cannot run it"), "{line}");
    std::fs::remove_dir_all(home).unwrap();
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
