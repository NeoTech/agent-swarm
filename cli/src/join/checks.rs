//! The checks of `coor join` that need no person (NeoTech/agent-swarm#496): the tools on PATH, the version against the broker `/health` (docs/protocol.md), the host label and `coor preflight`; one line each, never an exit code.

use std::io::Write;
use std::path::Path;

use serde_json::Value;

use crate::endpoint::Endpoint;
use crate::error::CoorError;
use crate::update_order::{check_target, Plan};

/// The programs that the first setup looks for. Only information: a missing
/// one is no error.
pub(crate) const TOOLS: [&str; 5] = ["claude", "codex", "tmux", "git", "gh"];

/// The result line of `coor preflight` with these words.
pub(crate) type Preflight<'a> =
    &'a dyn Fn(&[String], &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError>;

/// The outside answers of the checks. A test gives fixed answers.
pub(crate) struct Probe<'a> {
    /// The `/health` answer of a broker.
    pub health: &'a dyn Fn(&Endpoint) -> Result<Value, CoorError>,
    /// The result line of `coor preflight` with these words.
    pub preflight: Preflight<'a>,
    /// The machine id of this host (`host_label::machine_id`).
    pub machine: &'a dyn Fn() -> Option<String>,
}

/// The probes of a real run.
pub(crate) fn live_preflight(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String, CoorError> {
    let mut line = Vec::new();
    crate::preflight::run_to(words, env, &mut line)?;
    Ok(String::from_utf8_lossy(&line).trim().to_string())
}

pub(crate) const LIVE: Probe<'static> = Probe {
    health: &crate::http::health,
    preflight: &live_preflight,
    machine: &crate::host_label::machine_id,
};

/// True when `dir` has the program `name`. On Windows also `name.exe`,
/// `name.cmd` and `name.bat`.
fn has_program(dir: &Path, name: &str) -> bool {
    let names: &[String] = &if cfg!(windows) {
        vec![
            name.to_string(),
            format!("{name}.exe"),
            format!("{name}.cmd"),
            format!("{name}.bat"),
        ]
    } else {
        vec![name.to_string()]
    };
    names.iter().any(|file| is_program(&dir.join(file)))
}

fn is_program(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// `tools: found git gh; not found claude codex tmux`. It runs no program.
pub(crate) fn tools_line(path: Option<&str>) -> String {
    let dirs: Vec<std::path::PathBuf> = path
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    let (found, missing): (Vec<&str>, Vec<&str>) = TOOLS
        .iter()
        .partition(|name| dirs.iter().any(|dir| has_program(dir, name)));
    let list = |names: &[&str]| {
        if names.is_empty() {
            "none".to_string()
        } else {
            names.join(" ")
        }
    };
    format!(
        "tools: found {}; not found {}",
        list(&found),
        list(&missing)
    )
}

/// The version of this coor against the release of the broker.
pub(crate) fn version_line(current: &str, health: Result<Value, CoorError>) -> String {
    let health = match health {
        Ok(health) => health,
        Err(err) => {
            return format!("version: coor {current}; cannot read the broker version: {err}")
        }
    };
    match check_target(current, &health) {
        Plan::Install(tag) => format!(
            "version: coor {current} is older than the broker ({tag}); run coor self-update --to {tag}"
        ),
        Plan::Current(tag) => format!("version: coor {current}, the release of the broker ({tag})"),
        Plan::Refuse(why) => format!("version: coor {current}; {why}"),
    }
}

/// The host label and where it comes from. It writes no file.
pub(crate) fn host_label_line(home: &Path, machine: &dyn Fn() -> Option<String>) -> String {
    let config = match crate::host::load_config(home) {
        Ok(config) => config,
        Err(err) => return format!("host label: cannot read it: {err}"),
    };
    match crate::host_label::peek_label(home, &config, machine) {
        Some((label, from)) => format!(
            "host label: {label} (from {from}); coor join --host-label <label> sets an other one"
        ),
        None => "host label: none yet; coor makes h-<8 hex> at first use, or coor join --host-label <label> sets one".into(),
    }
}

/// The result of `coor preflight --no-report` with the settings folder of
/// the join. `--no-report`: a join sends no agent status.
pub(crate) fn preflight_line(
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
    probe: &Probe,
) -> String {
    let words = vec![
        "--no-report".to_string(),
        "--home".to_string(),
        home.to_string_lossy().into_owned(),
    ];
    match (probe.preflight)(&words, env) {
        Ok(line) => format!("preflight: {line}"),
        Err(err) => format!("preflight: cannot run it: {err}"),
    }
}

/// The checks that need no person, one line each. A failed write of a line
/// is ignored: the checks never change the result of the join.
pub(crate) fn report(
    home: &Path,
    worker: &str,
    env: &dyn Fn(&str) -> Option<String>,
    probe: &Probe,
    lines: &mut dyn Write,
) {
    let _ = writeln!(lines, "{}", tools_line(env("PATH").as_deref()));
    let health = Endpoint::parse(worker).and_then(|endpoint| (probe.health)(&endpoint));
    let _ = writeln!(lines, "{}", version_line(crate::VERSION, health));
    let _ = writeln!(lines, "{}", host_label_line(home, probe.machine));
    let _ = writeln!(lines, "{}", preflight_line(home, env, probe));
}

#[cfg(test)]
#[path = "checks_tests.rs"]
mod tests;
