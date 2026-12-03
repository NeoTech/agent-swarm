//! Tests of the `coor preflight` hook, its time limit and the exit codes of a whole run (NeoTech/agent-swarm#265). Unix only: the hooks are shell scripts.
#![cfg(unix)]

use std::time::Duration;

use crate::error::CoorError;
use crate::preflight::*;
use crate::preflight_checks::*;
use crate::preflight_tests::{temp, wait_reason};

fn hook(dir: &std::path::Path, name: &str, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path.display().to_string()
}

#[test]
fn the_hook_gives_its_last_line_and_a_hang_gives_the_timeout() {
    let dir = temp();
    let limit = Duration::from_secs(10);
    let line = |body: &str, name: &str| run_hook(&hook(&dir, name, body), limit).outcome.line();
    assert_eq!(
        line(
            "echo checking leases\necho 'WAIT no build slot retry=600'\necho",
            "wait.sh"
        ),
        "WAIT no build slot retry=600"
    );
    assert_eq!(
        line("echo 'READY review-only'", "review.sh"),
        "READY review-only"
    );
    assert_eq!(
        line("echo all good; exit 0", "none.sh"),
        "WAIT preflight hook gave no result line"
    );
    let missing = dir.join("missing.sh").display().to_string();
    assert_eq!(
        run_hook(&missing, limit).outcome.line(),
        "WAIT preflight hook cannot start"
    );
    let started = std::time::Instant::now();
    let hang = run_hook(
        &hook(&dir, "hang.sh", "sleep 30"),
        Duration::from_millis(300),
    );
    assert_eq!(wait_reason(&hang.outcome), "preflight hook timeout");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_timeout_also_kills_a_child_process_of_the_hook() {
    let dir = temp();
    let mark = dir.join("child-ran");
    let script = format!("(sleep 2; touch '{}') &\nsleep 30", mark.display());
    let hang = run_hook(&hook(&dir, "tree.sh", &script), Duration::from_millis(300));
    assert_eq!(wait_reason(&hang.outcome), "preflight hook timeout");
    std::thread::sleep(Duration::from_secs(3));
    assert!(
        !mark.exists(),
        "the child of the hook still ran after the timeout"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn run_combines_the_checks_and_the_hook_into_the_exit_code() {
    let home = temp();
    let open =
        "[preflight]\nmin_disk_gb = 0\nmax_load = 1e9\nmin_memory_mb = 0\nmax_swap_percent = 100\n";
    let args = |extra: &[&str]| -> Vec<String> {
        let mut args = vec![
            "--no-report".to_string(),
            "--home".into(),
            home.display().to_string(),
        ];
        args.extend(extra.iter().map(|s| s.to_string()));
        args
    };
    let env = |_: &str| None;
    std::fs::write(home.join("config.toml"), open).unwrap();
    assert_eq!(run(&args(&[]), &env).unwrap(), EXIT_READY_FULL);
    for (body, code) in [
        ("echo 'READY review-only'", EXIT_READY_REVIEW),
        ("echo 'WAIT no build slot retry=600'", EXIT_WAIT),
        ("sleep 30", EXIT_WAIT),
    ] {
        let path = hook(&home, "hook.sh", body);
        let config = format!("preflight_hook = \"{path}\"\n{open}hook_timeout = 1\n");
        std::fs::write(home.join("config.toml"), config).unwrap();
        assert_eq!(run(&args(&[]), &env).unwrap(), code, "{body}");
    }
    // A built-in WAIT does not run the hook.
    let marker = home.join("ran");
    let path = hook(
        &home,
        "mark.sh",
        &format!("touch '{}'\necho READY", marker.display()),
    );
    let config = format!("preflight_hook = \"{path}\"\n[preflight]\nmin_disk_gb = 1e12\n");
    std::fs::write(home.join("config.toml"), config).unwrap();
    assert_eq!(run(&args(&[]), &env).unwrap(), EXIT_WAIT);
    assert!(!marker.exists());
    assert!(matches!(
        run(&args(&["extra"]), &env),
        Err(CoorError::Usage(_))
    ));
    assert!(matches!(
        run(&args(&["--bogus"]), &env),
        Err(CoorError::Usage(_))
    ));
    std::fs::remove_dir_all(home).unwrap();
}
