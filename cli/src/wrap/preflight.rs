//! Preflight pace checks of `coor wrap` (NeoTech/agent-swarm#541): run `coor preflight --tool` before starting and before each task handed to the tool, wait on `WAIT`, and give the review-only notice on `READY review-only`; format and exit codes from docs/protocol.md, section 25.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::message::contains_token;
use crate::preflight::{self, Level, Outcome};
use crate::preflight_checks::kill_tree;
use crate::preflight_tool::Tool;
use crate::settings::Overrides;

use super::deliver::Deliverer;
use super::feed::Log;

/// Fixed notice handed to the tool when preflight returns `READY review-only`
/// (matches the `coor agent run` loop prompt in `skill/coor/SKILL.md`).
pub const REVIEW_ONLY_NOTICE: &str =
    "[coor wrap] Preflight level: review-only. With review-only, take no new issue.";

/// Default retry wait in seconds when `WAIT` omits `retry=<s>`.
pub const DEFAULT_RETRY_S: u64 = 300;

/// Longest run of `coor preflight` before it counts as a timeout.
pub const PREFLIGHT_LIMIT: Duration = Duration::from_secs(120);

const MAX_WAIT_S: u64 = 3600;
const MAX_OUTPUT: usize = 64 * 1024;

/// Runs `coor preflight` synchronously and returns the parsed outcome.
pub type Checker = Arc<dyn Fn() -> Outcome + Send + Sync>;

/// What a preflight task gate decides for the next task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow { review_notice: bool },
    Hold,
}

enum GateState {
    Idle,
    Checking(Receiver<Outcome>),
    WaitingUntil(Instant),
    Ready,
}

/// Asynchronous per-task preflight gate shared by typed and channel delivery.
pub struct Gate {
    checker: Checker,
    state: GateState,
    last_level: Option<Level>,
}

impl Gate {
    /// Start a task gate seeded with the outcome from the startup check.
    pub fn new(initial: Level, checker: Checker) -> Gate {
        Gate {
            checker,
            state: GateState::Idle,
            last_level: Some(initial),
        }
    }

    /// Poll whether a waiting task may be handed to the tool now.
    pub fn poll(&mut self, now: Instant, has_task: bool, note: &mut dyn FnMut(&str)) -> Decision {
        match &self.state {
            GateState::Ready => {
                return Decision::Allow {
                    review_notice: false,
                }
            }
            GateState::WaitingUntil(until) => {
                if now < *until {
                    return Decision::Hold;
                }
                self.state = GateState::Idle;
            }
            GateState::Idle => {}
            GateState::Checking(rx) => match rx.try_recv() {
                Ok(outcome) => return self.finish(now, outcome, note),
                Err(TryRecvError::Empty) => return Decision::Hold,
                Err(TryRecvError::Disconnected) => {
                    let wait = Outcome::wait("preflight check ended", Some(60));
                    return self.finish(now, wait, note);
                }
            },
        }
        if !has_task {
            return Decision::Allow {
                review_notice: false,
            };
        }
        let (tx, rx) = mpsc::channel();
        let checker = Arc::clone(&self.checker);
        std::thread::spawn(move || {
            let _ = tx.send(checker());
        });
        self.state = GateState::Checking(rx);
        Decision::Hold
    }

    fn finish(&mut self, now: Instant, outcome: Outcome, note: &mut dyn FnMut(&str)) -> Decision {
        match outcome {
            Outcome::Ready(level) => {
                let review_notice =
                    level == Level::ReviewOnly && self.last_level != Some(Level::ReviewOnly);
                if review_notice {
                    note("coor wrap: preflight READY review-only");
                } else if level == Level::Full && self.last_level == Some(Level::ReviewOnly) {
                    note("coor wrap: preflight READY full");
                }
                self.last_level = Some(level);
                self.state = GateState::Ready;
                Decision::Allow { review_notice }
            }
            Outcome::Wait { reason, retry } => {
                let wait_s = clamp_wait(retry);
                note(&format!(
                    "coor wrap: preflight WAIT {reason}: next try in {wait_s} s"
                ));
                self.last_level = None;
                self.state = GateState::WaitingUntil(now + Duration::from_secs(wait_s));
                Decision::Hold
            }
        }
    }

    /// Call after handing one task to the tool so the next task runs a fresh check.
    pub fn task_handed(&mut self) {
        if matches!(self.state, GateState::Ready) {
            self.state = GateState::Idle;
        }
    }
}

/// Apply task-time preflight gating to [`Deliverer`], returning whether a
/// fixed coor notice is queued ahead of tasks.
pub fn gate_pty(
    gate: Option<&mut Gate>,
    deliverer: &mut Deliverer,
    now: Instant,
    note: &mut dyn FnMut(&str),
) -> bool {
    let Some(gate) = gate else {
        deliverer.set_hold_tasks(false);
        return deliverer.has_notice();
    };
    let has_task = deliverer.has_waiting_task();
    match gate.poll(now, has_task, note) {
        Decision::Hold => deliverer.set_hold_tasks(true),
        Decision::Allow { review_notice } => {
            if review_notice {
                deliverer.notice(REVIEW_ONLY_NOTICE.into());
            }
            deliverer.set_hold_tasks(false);
        }
    }
    deliverer.has_notice()
}

/// Run initial preflight (waiting on `WAIT`) and build the channel and pty
/// task gates when `[wrap] preflight` is enabled and `tool` is a known tool.
pub fn prepare(
    enabled: bool,
    tool: &str,
    home: &Path,
    overrides: &Overrides,
    log: &Log,
) -> (Option<Gate>, Option<Gate>, bool) {
    let Some(known) = enabled.then(|| Tool::parse(tool)).flatten() else {
        return (None, None, false);
    };
    let overrides = overrides.clone();
    let home = home.to_path_buf();
    let note_log = log.clone();
    let checker: Checker = Arc::new(move || {
        let note_log = note_log.clone();
        run_cli(known, &home, &overrides, &move |line| {
            let _ = note_log.line(line);
        })
    });
    let initial = wait_before_start(
        &*checker,
        &mut |line| {
            let _ = log.line(line);
            eprintln!("{line}");
        },
        &mut |d| std::thread::sleep(d),
    );
    let review_only = initial == Level::ReviewOnly;
    (
        Some(Gate::new(initial, Arc::clone(&checker))),
        Some(Gate::new(initial, checker)),
        review_only,
    )
}

fn clamp_wait(retry: Option<u64>) -> u64 {
    retry.unwrap_or(DEFAULT_RETRY_S).clamp(1, MAX_WAIT_S)
}

/// Wait before starting the session until `coor preflight` returns `READY`.
pub fn wait_before_start(
    check: &dyn Fn() -> Outcome,
    log: &mut dyn FnMut(&str),
    sleep: &mut dyn FnMut(Duration),
) -> Level {
    loop {
        match check() {
            Outcome::Ready(level) => {
                if level == Level::ReviewOnly {
                    log("coor wrap: preflight READY review-only: session starts review-only");
                }
                return level;
            }
            Outcome::Wait { reason, retry } => {
                let wait_s = clamp_wait(retry);
                log(&format!(
                    "coor wrap: preflight WAIT {reason}: next try in {wait_s} s"
                ));
                sleep(Duration::from_secs(wait_s));
            }
        }
    }
}

/// Build the CLI arguments for `coor preflight --tool <tool> --home <home>`.
pub fn command_args(tool: Tool, home: &Path, overrides: &Overrides) -> Vec<String> {
    let mut args = vec![
        "preflight".into(),
        "--tool".into(),
        tool.name().into(),
        "--home".into(),
        home.display().to_string(),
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

/// Parse `coor preflight` exit status, stdout and stderr into an [`Outcome`]
/// and an optional diagnostic note.
pub fn parse_result(code: Option<i32>, stdout: &str, stderr: &str) -> (Outcome, Option<String>) {
    let line = stdout
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    if let (Some(0 | 10 | 20), Some(outcome)) = (code, preflight::parse_line(line)) {
        return (outcome, None);
    }
    let raw: String = stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("no stderr")
        .trim()
        .chars()
        .take(300)
        .collect();
    let why = if contains_token(&raw) {
        "stderr held a token; not shown".into()
    } else {
        raw
    };
    (
        Outcome::wait(&format!("preflight error (exit {code:?})"), None),
        Some(format!("coor wrap: preflight stderr: {why}")),
    )
}

fn read_bounded(mut stream: impl Read) -> String {
    let (mut kept, mut chunk) = (Vec::new(), [0u8; 8192]);
    while let Ok(n) = stream.read(&mut chunk) {
        if n == 0 {
            break;
        }
        let room = MAX_OUTPUT.saturating_sub(kept.len()).min(n);
        kept.extend_from_slice(&chunk[..room]);
    }
    String::from_utf8_lossy(&kept).into_owned()
}

fn wait_bounded(
    mut child: Child,
    limit: Duration,
) -> std::io::Result<(Option<ExitStatus>, String, String)> {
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
    loop {
        if let Some(status) = child.try_wait()? {
            let stdout = out_rx
                .recv_timeout(Duration::from_secs(1))
                .unwrap_or_default();
            let stderr = err_rx
                .recv_timeout(Duration::from_secs(1))
                .unwrap_or_default();
            return Ok((Some(status), stdout, stderr));
        }
        if deadline.is_some_and(|end| Instant::now() >= end) {
            kill_tree(&mut child);
            let _ = child.wait();
            return Ok((None, String::new(), String::new()));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Run the current executable with `coor preflight --tool <tool> --home <home>`.
pub fn run_cli(tool: Tool, home: &Path, overrides: &Overrides, note: &dyn Fn(&str)) -> Outcome {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(err) => {
            note(&format!("coor wrap: preflight: cannot find coor: {err}"));
            return Outcome::wait("cannot find coor", None);
        }
    };
    let mut command = Command::new(exe);
    command
        .args(command_args(tool, home, overrides))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            note(&format!("coor wrap: preflight: cannot run: {err}"));
            return Outcome::wait("cannot run preflight", None);
        }
    };
    match wait_bounded(child, PREFLIGHT_LIMIT) {
        Ok((Some(status), stdout, stderr)) => {
            let (outcome, diag) = parse_result(status.code(), &stdout, &stderr);
            if let Some(line) = diag {
                note(&line);
            }
            outcome
        }
        Ok((None, _, _)) => Outcome::wait(
            &format!("preflight timeout after {} s", PREFLIGHT_LIMIT.as_secs()),
            None,
        ),
        Err(err) => {
            note(&format!("coor wrap: preflight wait failed: {err}"));
            Outcome::wait("preflight wait failed", None)
        }
    }
}

#[cfg(test)]
#[path = "preflight_tests.rs"]
mod tests;
