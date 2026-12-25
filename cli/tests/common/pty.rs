//! A pseudo-terminal runner for the `--interactive` tests (NeoTech/agent-swarm#498): drives answer_prompts.py (Python pty).

use std::path::{Path, PathBuf};

fn python() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join("python3"))
        .find(|file| file.is_file())
        .expect("python3 on PATH")
}

/// Run coor on a pseudo-terminal and type each answer after its question.
/// Gives the exit code (124: timeout) and the terminal output.
pub fn pty(
    home: &Path,
    extra_env: &[(&str, &Path)],
    args: &[&str],
    answers: &[(&str, &str)],
) -> (Option<i32>, String) {
    let pairs: Vec<[&str; 2]> = answers.iter().map(|(q, a)| [*q, *a]).collect();
    let mut cmd = std::process::Command::new(python());
    cmd.arg(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/common/answer_prompts.py"
    ))
    .arg(env!("CARGO_BIN_EXE_coor"))
    .arg(serde_json::to_string(&pairs).unwrap())
    .args(args)
    .env_clear()
    .env("PATH", std::env::var_os("PATH").unwrap_or_default())
    .env("HOME", home)
    .env("USERPROFILE", home)
    .env("COOR_HOME", home)
    .env("HOSTNAME", "Test-Host");
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    // When Python ends, its pseudo-terminal closes, and coor gets SIGHUP.
    super::tied::tie(&mut cmd);
    let out = cmd.output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}
