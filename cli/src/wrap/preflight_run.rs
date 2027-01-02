//! One run of `coor preflight --tool` for `coor wrap` (NeoTech/agent-swarm#541): the arguments, the bounded process, and the result line with a diagnostic that never shows a token; format and exit codes from docs/protocol.md, section 25.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::message::contains_token;
use crate::preflight::{self, Outcome};
use crate::preflight_checks::kill_tree;
use crate::preflight_first_run;
use crate::preflight_report::OLD_BROKER;
use crate::preflight_tool::Tool;
use crate::settings::Overrides;

/// The time of one `coor preflight` run for all checks but the usage command.
const OTHER_CHECKS: Duration = Duration::from_secs(90);

/// Longest run of `coor preflight` before it counts as a timeout: the
/// `timeout` of `[preflight.usage.<tool>]` (default 30 s, at most 3600 s) and
/// the time of the other checks. A config that cannot be read gives the
/// default: `coor preflight` then reports the error itself.
pub fn run_limit(tool: Tool, home: &Path) -> Duration {
    let usage = preflight::load_config(home)
        .map(|limits| limits.usage)
        .unwrap_or_default();
    OTHER_CHECKS.saturating_add(Duration::from_secs(usage.profile(tool).timeout))
}

/// The most bytes that are kept of one output stream.
const MAX_OUTPUT: usize = 64 * 1024;
/// The most characters of a stderr line that go to the log.
const MAX_SHOWN: usize = 300;

/// The kept text of one output stream.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Captured {
    pub text: String,
    /// True when bytes are missing: over the limit, or a failed read.
    pub cut: bool,
}

/// Build the CLI arguments for `coor preflight --tool <tool> --home <home>`.
/// The tool must run once before its first session file can exist, so a
/// missing file must not hold the start or a task.
pub fn command_args(tool: Tool, home: &Path, overrides: &Overrides) -> Vec<String> {
    let mut args = vec![
        "preflight".into(),
        "--tool".into(),
        tool.name().into(),
        "--home".into(),
        home.display().to_string(),
        format!("--{}", preflight_first_run::OPTION),
    ];
    if let Some(url) = &overrides.worker_url {
        args.extend(["--worker-url".into(), url.clone()]);
    }
    if let Some(channel) = &overrides.channel {
        args.extend(["--channel".into(), channel.clone()]);
    }
    if let Some(agent_id) = &overrides.agent_id {
        args.extend(["--agent-id".into(), agent_id.clone()]);
    }
    args
}

/// The environment markers of the other tools (#579). `coor wrap` starts
/// `tool`, so a marker of the shell around it (for example `CLAUDECODE`) says
/// nothing about the tool and would give `WAIT tool mismatch` with no end.
pub fn other_markers(tool: Tool, home: &Path) -> Vec<String> {
    let usage = preflight::load_config(home)
        .map(|limits| limits.usage)
        .unwrap_or_default();
    let own = usage.profile(tool).markers;
    Tool::ALL
        .into_iter()
        .filter(|other| *other != tool)
        .flat_map(|other| usage.profile(other).markers)
        .filter(|name| !own.contains(name) && !name.is_empty())
        .collect()
}

/// The line of a broker that stores no preflight results: the checks of the
/// broker (a pause, a hold) are off then, and a `READY` alone hides it (#579).
pub fn broker_warning(stderr: &Captured) -> Option<String> {
    let old = stderr.text.lines().any(|line| line == OLD_BROKER);
    old.then(|| format!("coor wrap: {OLD_BROKER}"))
}

/// The part of stderr that can go to the log. The token check reads the
/// whole text before the line is cut: a cut token has no form to find. Text
/// with missing bytes is not shown, because its token can be a cut one.
fn shown(stderr: &Captured) -> String {
    if stderr.cut {
        return "stderr was not complete; not shown".into();
    }
    if contains_token(&stderr.text) {
        return "stderr held a token; not shown".into();
    }
    let line = stderr.text.lines().rev().find(|l| !l.trim().is_empty());
    let line = line.unwrap_or("no stderr").trim();
    line.chars().take(MAX_SHOWN).collect()
}

/// Parse `coor preflight` exit status, stdout and stderr into an [`Outcome`]
/// and an optional diagnostic note.
pub fn parse_result(
    code: Option<i32>,
    stdout: &str,
    stderr: &Captured,
) -> (Outcome, Option<String>) {
    let line = stdout.lines().rev().find(|l| !l.trim().is_empty());
    let outcome = preflight::parse_line(line.unwrap_or(""));
    if let (Some(0 | 10 | 20), Some(outcome)) = (code, outcome) {
        return (outcome, None);
    }
    (
        Outcome::wait(&format!("preflight error (exit {code:?})"), None),
        Some(format!("coor wrap: preflight stderr: {}", shown(stderr))),
    )
}

/// Read a stream to its end and keep the first [`MAX_OUTPUT`] bytes.
pub fn read_bounded(mut stream: impl Read) -> Captured {
    let (mut kept, mut chunk, mut cut) = (Vec::new(), [0u8; 8192], false);
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let room = MAX_OUTPUT.saturating_sub(kept.len()).min(n);
                kept.extend_from_slice(&chunk[..room]);
                cut |= room < n;
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => {
                cut = true;
                break;
            }
        }
    }
    Captured {
        text: String::from_utf8_lossy(&kept).into_owned(),
        cut,
    }
}

fn wait_bounded(
    mut child: Child,
    limit: Duration,
) -> std::io::Result<Option<(ExitStatus, Captured, Captured)>> {
    let (out_tx, out_rx) = mpsc::channel();
    if let Some(stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            let _ = out_tx.send(read_bounded(stdout));
        });
    }
    let (err_tx, err_rx) = mpsc::channel();
    if let Some(stderr) = child.stderr.take() {
        std::thread::spawn(move || {
            let _ = err_tx.send(read_bounded(stderr));
        });
    }
    let deadline = Instant::now().checked_add(limit);
    let take = |rx: mpsc::Receiver<Captured>| {
        rx.recv_timeout(Duration::from_secs(1)).unwrap_or(Captured {
            text: String::new(),
            cut: true,
        })
    };
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some((status, take(out_rx), take(err_rx))));
        }
        if deadline.is_some_and(|end| Instant::now() >= end) {
            kill_tree(&mut child);
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The result of one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub outcome: Outcome,
    /// `READY` with no usage reading: the tool has no session file yet.
    pub no_session_yet: bool,
    /// A line of a check with a valid result that the user must see.
    pub warning: Option<String>,
}

impl From<Outcome> for Checked {
    fn from(outcome: Outcome) -> Checked {
        Checked {
            outcome,
            no_session_yet: false,
            warning: None,
        }
    }
}

/// Run `exe`, the coor file of the start of this wrap (#697), with
/// `coor preflight --tool <tool> --home <home>`.
pub fn run_cli(
    exe: Option<&Path>,
    tool: Tool,
    home: &Path,
    overrides: &Overrides,
    note: &dyn Fn(&str),
) -> Checked {
    let Some(exe) = exe else {
        note("coor wrap: preflight: cannot find the coor program file");
        return Outcome::wait("cannot find coor", None).into();
    };
    let mut command = Command::new(exe);
    command
        .args(command_args(tool, home, overrides))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in other_markers(tool, home) {
        command.env_remove(name);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            note(&format!(
                "coor wrap: preflight: cannot run {}: {err}",
                exe.display()
            ));
            return Outcome::wait("cannot run preflight", None).into();
        }
    };
    let limit = run_limit(tool, home);
    match wait_bounded(child, limit) {
        Ok(Some((status, stdout, stderr))) => {
            let (outcome, diag) = parse_result(status.code(), &stdout.text, &stderr);
            // Also with `WAIT`: else the user does not see that the checks of
            // the broker are off (#579). A failed run shows its stderr.
            let warning = diag.is_none().then(|| broker_warning(&stderr)).flatten();
            if let Some(line) = diag {
                note(&line);
            }
            let ready = matches!(outcome, Outcome::Ready(_));
            Checked {
                warning,
                no_session_yet: ready && preflight_first_run::is_marked(&stdout.text),
                outcome,
            }
        }
        Ok(None) => Outcome::wait(
            &format!("preflight timeout after {} s", limit.as_secs()),
            None,
        )
        .into(),
        Err(err) => {
            note(&format!("coor wrap: preflight wait failed: {err}"));
            Outcome::wait("preflight wait failed", None).into()
        }
    }
}

#[cfg(test)]
#[path = "preflight_run_tests.rs"]
mod tests;
