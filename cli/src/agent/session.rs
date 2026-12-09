//! One headless session of `coor agent run` (NeoTech/agent-swarm#330): start the tool of the profile in its own process group with a closed stdin, keep its answer and log in `runs/`, end it at the time limit or on SIGTERM; agy is resumed until the RESULT line (#330 comment on grok and agy).

use std::fs::File;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::error::CoorError;
use crate::tool_session::{self, Capture, Plan};

use super::signals;

/// The time that a session gets to end after SIGTERM.
const GRACE: Duration = Duration::from_secs(10);

/// The end of one session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    /// The exit code. `None` after a signal, the time limit or a stop.
    pub code: Option<i32>,
    pub timed_out: bool,
    /// The loop got SIGTERM: the session was ended.
    pub stopped: bool,
    /// The last RESULT line of the answer.
    pub result: Option<String>,
    pub resumes: u32,
}

/// The files of one session.
pub struct Files {
    pub result: PathBuf,
    pub log: PathBuf,
}

/// What the session needs besides the plan.
pub struct Run<'a> {
    pub plan: &'a Plan,
    pub clone: &'a Path,
    pub files: &'a Files,
    pub deadline: Instant,
    /// The pause between agy resumes.
    pub resume_pause: Duration,
    /// The variables that the session must not see (COOR_* of the shell,
    /// tool markers of a session that started this loop).
    pub hide: &'a [String],
    /// The settings folder of the agent.
    pub coor_home: &'a Path,
}

fn io(what: &str, path: &Path) -> impl FnOnce(std::io::Error) -> CoorError {
    let text = format!("cannot {what} {}", path.display());
    move |err| CoorError::Io(format!("{text}: {err}"))
}

fn command(run: &Run, args: &[String]) -> Command {
    let mut command = Command::new(run.plan.program);
    command
        .args(args)
        .current_dir(run.clone)
        .stdin(Stdio::null());
    for key in run.hide.iter().chain(&run.plan.remove_env) {
        command.env_remove(key);
    }
    command.env("COOR_HOME", run.coor_home);
    // coor refuses the subcommands outside the round set with this folder (#399).
    command.env(crate::session_guard::ENV_SESSION_HOME, run.coor_home);
    for (key, value) in &run.plan.set_env {
        command.env(key, value);
    }
    command
}

/// Run one child to its end, in its own process group with a watchdog
/// ([`signals::Group`]): the time limit, SIGTERM and the end of the loop
/// (also SIGKILL or a crash) end each process of it. `pump` handles the
/// loop events while it runs.
pub fn wait_child(
    mut command: Command,
    stdout: File,
    stderr: File,
    deadline: Instant,
    pump: &mut dyn FnMut(),
) -> Result<(Option<i32>, bool, bool), CoorError> {
    let group = signals::Group::start()?;
    let pgid = i32::try_from(group.id())
        .map_err(|_| CoorError::Io("the session process group id is out of range".into()))?;
    let mut child = command
        .process_group(pgid)
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .map_err(|err| CoorError::Io(format!("cannot start the session: {err}")))?;
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|err| CoorError::Io(format!("cannot wait for the session: {err}")))?
        {
            // A process that the session left in the background (a build,
            // a shell) must not run on into the next round.
            group.end_rest();
            return Ok((status.code(), false, false));
        }
        if signals::requested() {
            group.end(&mut child, GRACE);
            return Ok((None, false, true));
        }
        if Instant::now() >= deadline {
            group.end(&mut child, GRACE);
            return Ok((None, true, false));
        }
        pump();
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn append_log(path: &Path) -> Result<File, CoorError> {
    File::options()
        .create(true)
        .append(true)
        .open(path)
        .map_err(io("open", path))
}

/// Run the session of `run.plan`.
pub fn run(run: &Run, pump: &mut dyn FnMut()) -> Result<Ended, CoorError> {
    let files = run.files;
    let log = append_log(&files.log)?;
    let err_log = log.try_clone().map_err(io("open", &files.log))?;
    match run.plan.capture {
        Capture::Stdout | Capture::ResultFlag => {
            let stdout = if run.plan.capture == Capture::Stdout {
                File::create(&files.result).map_err(io("create", &files.result))?
            } else {
                log
            };
            let (code, timed_out, stopped) = wait_child(
                command(run, &run.plan.args),
                stdout,
                err_log,
                run.deadline,
                pump,
            )?;
            let answer = std::fs::read_to_string(&files.result).unwrap_or_default();
            Ok(Ended {
                code,
                timed_out,
                stopped,
                result: tool_session::result_line(&answer),
                resumes: 0,
            })
        }
        Capture::AgyJson => agy(run, err_log, pump),
    }
}

/// agy: one conversation, resumed until the answer has a RESULT line.
fn agy(run: &Run, log: File, pump: &mut dyn FnMut()) -> Result<Ended, CoorError> {
    let files = run.files;
    let json = files.result.with_extension("agy.json");
    let mut answer = String::new();
    let mut args = run.plan.args.clone();
    let mut resumes = 0;
    let ended = loop {
        let out = File::create(&json).map_err(io("create", &json))?;
        let err = log.try_clone().map_err(io("open", &files.log))?;
        let (code, timed_out, stopped) =
            wait_child(command(run, &args), out, err, run.deadline, pump)?;
        let stdout = std::fs::read_to_string(&json).unwrap_or_default();
        let (id, response) = tool_session::agy_answer(&stdout);
        if !answer.is_empty() {
            answer.push('\n');
        }
        answer.push_str(&response);
        std::fs::write(&files.result, &answer).map_err(io("write", &files.result))?;
        let result = tool_session::result_line(&answer);
        let done = result.is_some() || timed_out || stopped || resumes >= tool_session::AGY_RESUMES;
        match (done, id) {
            (false, Some(id)) => {
                resumes += 1;
                use std::io::Write;
                let _ = writeln!(
                    &log,
                    "--- coor agent run: resume {resumes} of the agy conversation"
                );
                args = tool_session::agy_resume(run.plan, &id);
                let end = Instant::now() + run.resume_pause;
                while Instant::now() < end && !signals::requested() {
                    pump();
                    std::thread::sleep(Duration::from_millis(100));
                }
                if signals::requested() {
                    break Ended {
                        code,
                        timed_out,
                        stopped: true,
                        result,
                        resumes,
                    };
                }
            }
            _ => {
                break Ended {
                    code,
                    timed_out,
                    stopped: stopped || signals::requested(),
                    result,
                    resumes,
                }
            }
        }
    };
    let _ = std::fs::remove_file(&json);
    Ok(ended)
}
