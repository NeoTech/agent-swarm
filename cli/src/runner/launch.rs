//! Start of one ephemeral runner in its own new directory, with the job-started hook (decision D2, control 3, of docs/decisions/304-runner-enrolment.md); the input variable and the files are from the source of actions/runner, the hook from the GitHub docs ("Running scripts before or after a job"); NeoTech/agent-swarm#304.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::serve::say;
use super::store::take_lock;
use crate::channel::Channel;
use crate::cursor::{create_private_dir, Lock};
use crate::error::CoorError;

const ENV_CONFIG: &str = "ACTIONS_RUNNER_INPUT_JITCONFIG";
const ENV_HOOK: &str = "ACTIONS_RUNNER_HOOK_JOB_STARTED";
/// The variables that the runner gets. Each other one stays out: the
/// environment of coor can have a token. A job needs more? The runner reads
/// the file `.env` of its directory.
const PASSED: [&str; 18] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "TZ",
    "TMPDIR",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "XDG_RUNTIME_DIR",
];
/// The files of a configured runner. A template with one of them would start that runner.
const CONFIGURED: [&str; 3] = [".runner", ".credentials", ".credentials_rsaparams"];
/// The folders of an old runner that a new one does not need.
const NOT_COPIED: [&str; 2] = ["_work", "_diag"];

fn failed(what: &str, path: &Path, err: &std::io::Error) -> CoorError {
    CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
}

/// Check the folder of `--runner-dir`: an unpacked actions/runner release that is not configured.
pub(super) fn check_template(dir: &Path) -> Result<(), CoorError> {
    let bad = |why: &str| {
        Err(CoorError::Config(format!(
            "--runner-dir {}: {why}",
            dir.display()
        )))
    };
    if !dir.join("run.sh").is_file() {
        return bad("no run.sh; unpack the actions/runner release there");
    }
    if CONFIGURED
        .iter()
        .any(|name| std::fs::symlink_metadata(dir.join(name)).is_ok())
    {
        return bad("it has a configured runner; use a new copy of the release");
    }
    // The runner reads this file after its environment, so the file could switch the hook off.
    let env = match std::fs::read(dir.join(".env")) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).to_uppercase(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(failed("read", &dir.join(".env"), &err)),
    };
    if env.contains("ACTIONS_RUNNER_HOOK_") || env.contains("ACTIONS_RUNNER_INPUT_") {
        return bad(
            "its .env must not set ACTIONS_RUNNER_HOOK_ or ACTIONS_RUNNER_INPUT_ variables",
        );
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path, top: bool) -> Result<(), CoorError> {
    create_private_dir(to)?;
    let entries = std::fs::read_dir(from).map_err(|err| failed("read", from, &err))?;
    for entry in entries {
        let entry = entry.map_err(|err| failed("read", from, &err))?;
        let (name, path) = (entry.file_name(), entry.path());
        if top && NOT_COPIED.iter().any(|skip| name == *skip) {
            continue;
        }
        let target = to.join(&name);
        let kind = entry
            .file_type()
            .map_err(|err| failed("read", &path, &err))?;
        if kind.is_dir() {
            copy_tree(&path, &target, false)?;
        } else if kind.is_symlink() {
            copy_link(&path, &target).map_err(|err| failed("copy", &path, &err))?;
        } else if kind.is_file() {
            std::fs::copy(&path, &target).map_err(|err| failed("copy", &path, &err))?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn copy_link(from: &Path, to: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(std::fs::read_link(from)?, to)
}

#[cfg(not(unix))]
fn copy_link(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::copy(from, to).map(|_| ())
}

/// The directory of one runner. It has the secret files of the runner, so a
/// drop removes it, also after an error.
pub(super) struct RunDir {
    path: PathBuf,
    lock: Option<(Lock, PathBuf)>,
}

impl RunDir {
    /// Remove the directories of crashed runs, then copy the runner to a new one (mode 0700).
    pub(super) fn make(
        runs: &Path,
        name: &str,
        template: &Path,
        diag: &mut dyn Write,
    ) -> Result<RunDir, CoorError> {
        // The runner starts in its own directory, so a relative settings folder would not be found there.
        let runs = &std::path::absolute(runs).map_err(|err| failed("find", runs, &err))?;
        create_private_dir(runs)?;
        sweep(runs, diag);
        let lock_path = runs.join(format!("{name}.lock"));
        let lock = take_lock(&lock_path, false)?
            .ok_or_else(|| CoorError::Io(format!("the runner {name} runs already")))?;
        let path = runs.join(name);
        if std::fs::symlink_metadata(&path).is_ok() {
            return Err(CoorError::Io(format!("{} exists", path.display())));
        }
        let dir = RunDir {
            path,
            lock: Some((lock, lock_path)),
        };
        create_private_dir(&dir.path)?;
        copy_tree(template, &dir.app(), true)?;
        Ok(dir)
    }

    fn app(&self) -> PathBuf {
        self.path.join("app")
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
        if let Some((lock, path)) = self.lock.take() {
            let _ = std::fs::remove_file(path);
            drop(lock);
        }
    }
}

/// Remove each directory that no process holds: coor ended there without its clean-up.
fn sweep(runs: &Path, diag: &mut dyn Write) {
    let Ok(entries) = std::fs::read_dir(runs) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let mut lock_path = path.clone().into_os_string();
        lock_path.push(".lock");
        let lock_path = PathBuf::from(lock_path);
        let Ok(Some(lock)) = take_lock(&lock_path, false) else {
            continue;
        };
        match std::fs::remove_dir_all(&path) {
            Ok(()) => say(
                diag,
                "removed the directory of a runner that ended without its clean-up",
            ),
            Err(err) => say(
                diag,
                &format!(
                    "remove {} by hand, it can hold a runner secret: {err}",
                    path.display()
                ),
            ),
        }
        let _ = std::fs::remove_file(&lock_path);
        drop(lock);
    }
}

/// A POSIX shell pattern that matches a text in any case. No program is
/// started: a hook that needs `tr` could fail open.
fn any_case(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// The hook script. The event names and the channel are of a checked form with no shell character.
pub(super) fn hook_text(channel: &Channel, events: &[String]) -> String {
    format!(
        "#!/bin/sh\n\
         # Made by coor runner add (NeoTech/agent-swarm#304). A non-zero exit fails the job before its first step.\n\
         case \"${{GITHUB_EVENT_NAME:-}}\" in\n\
         {events}) ;;\n\
         *) echo 'coor: this runner does not take a job of this event' >&2; exit 1 ;;\n\
         esac\n\
         case \"${{GITHUB_REPOSITORY:-}}\" in\n\
         {repo}) ;;\n\
         *) echo 'coor: this runner does not take a job of this repository' >&2; exit 1 ;;\n\
         esac\n\
         exit 0\n",
        events = events.join("|"),
        repo = any_case(channel.as_str()),
    )
}

/// Write the hook beside the runner, not in it.
pub(super) fn write_hook(
    dir: &RunDir,
    channel: &Channel,
    events: &[String],
) -> Result<PathBuf, CoorError> {
    let path = dir.path.join("hook").join("job-started.sh");
    crate::install::secret_file::write_new_private(&path, &hook_text(channel, events))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o500))
            .map_err(|err| failed("protect", &path, &err))?;
    }
    Ok(path)
}

/// The command of the runner. The config goes into the environment of the
/// child only: not into an argument, which each user of the host can read.
pub(super) fn command(
    dir: &RunDir,
    hook: &Path,
    config: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Command {
    let app = dir.app();
    let mut command = Command::new(app.join("run.sh"));
    command.current_dir(&app).env_clear();
    for name in PASSED {
        if let Some(value) = env(name) {
            command.env(name, value);
        }
    }
    command
        .env(ENV_HOOK, hook)
        .env(ENV_CONFIG, config)
        .stdin(std::process::Stdio::null());
    command
}

/// Run the runner to its end. `stop` is asked again and again; `true` ends the
/// runner and each process of its job. `Ok(None)`: it was stopped.
#[cfg(unix)]
pub(super) fn run(
    command: &mut Command,
    stop: &mut dyn FnMut() -> bool,
) -> Result<Option<i32>, CoorError> {
    use crate::agent::signals::Group;
    use std::os::unix::process::CommandExt;
    use std::time::Duration;
    let group = Group::start()?;
    let pgid = i32::try_from(group.id())
        .map_err(|_| CoorError::Io("the process group id of the runner is out of range".into()))?;
    let mut child = command
        .process_group(pgid)
        .spawn()
        .map_err(|err| CoorError::Io(format!("cannot start the runner: {}", err.kind())))?;
    loop {
        let status = child
            .try_wait()
            .map_err(|err| CoorError::Io(format!("cannot wait for the runner: {err}")))?;
        if let Some(status) = status {
            group.end_rest();
            return Ok(Some(status.code().unwrap_or(1)));
        }
        if stop() {
            group.end(&mut child, Duration::from_secs(10));
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(not(unix))]
pub(super) fn run(
    _command: &mut Command,
    _stop: &mut dyn FnMut() -> bool,
) -> Result<Option<i32>, CoorError> {
    Err(no_host())
}

/// The host side needs process groups and the shell hook.
#[cfg_attr(unix, allow(dead_code))]
pub(super) fn no_host() -> CoorError {
    CoorError::Unsupported(
        "coor runner add needs Linux or macOS: run it in WSL or on another host".into(),
    )
}

#[cfg(all(test, unix))]
#[path = "launch_tests.rs"]
mod tests;
