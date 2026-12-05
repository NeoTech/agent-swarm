//! The clone of an agent folder (NeoTech/agent-swarm#329): `git clone` and the origin and upstream remotes, from the git-clone(1) and git-remote(1) manuals.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::channel::Channel;
use crate::error::CoorError;

/// The clone address of `owner/repo`.
pub fn url(base: &str, repo: &Channel) -> String {
    format!("{base}/{}.git", repo.as_str())
}

/// The remotes that the clone must have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remotes {
    pub origin: String,
    pub upstream: Option<String>,
}

fn git(dir: Option<&Path>, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    if let Some(dir) = dir {
        command.arg("-C").arg(dir);
    }
    command
        .args(args)
        // A clone must not wait at a prompt that nobody sees: no terminal
        // prompt, no Git Credential Manager window, no ssh question.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .stdin(Stdio::null());
    if std::env::var_os("GIT_SSH_COMMAND").is_none() && std::env::var_os("GIT_SSH").is_none() {
        command.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    command
}

/// The stored URL of a remote. Not `git remote get-url`: that applies
/// `url.<base>.insteadOf` of the user, and the URL then differs on each run.
fn remote(dir: &Path, name: &str) -> Result<Option<String>, CoorError> {
    let key = format!("remote.{name}.url");
    let out = git(Some(dir), &["config", "--get", &key])
        .stderr(Stdio::null())
        .output()
        .map_err(|err| CoorError::Io(format!("cannot run git: {err}")))?;
    Ok(out
        .status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string()))
}

/// The differences of the clone in `dir`. An empty list: the clone is as
/// expected. A difference that init cannot repair is an error.
pub fn drift(dir: &Path, want: &Remotes) -> Result<Vec<Change>, CoorError> {
    match std::fs::symlink_metadata(dir) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(vec![Change::Clone]),
        Err(err) => {
            return Err(CoorError::Io(format!(
                "cannot read {}: {err}",
                dir.display()
            )))
        }
        Ok(meta) if !meta.is_dir() => {
            return Err(CoorError::Config(format!(
                "{} is not a folder; move it away",
                dir.display()
            )))
        }
        Ok(_) => {}
    }
    if !dir.join(".git").exists() {
        return Err(CoorError::Config(format!(
            "{} is not a git clone; move it away and run init again",
            dir.display()
        )));
    }
    let origin = remote(dir, "origin")?;
    if origin.as_deref() != Some(want.origin.as_str()) {
        return Err(CoorError::Config(format!(
            "the clone {} has origin {}, not {}; fix the remote or move the clone away",
            dir.display(),
            origin.as_deref().unwrap_or("(none)"),
            want.origin
        )));
    }
    let Some(upstream) = &want.upstream else {
        return Ok(Vec::new());
    };
    match remote(dir, "upstream")? {
        None => Ok(vec![Change::AddUpstream]),
        Some(found) if found == *upstream => Ok(Vec::new()),
        Some(found) => Err(CoorError::Config(format!(
            "the clone {} has upstream {found}, not {upstream}; fix the remote",
            dir.display()
        ))),
    }
}

/// A change that init makes to the clone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Clone,
    AddUpstream,
}

fn run(mut command: Command, what: &str) -> Result<(), CoorError> {
    let out = command
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| CoorError::Io(format!("cannot run git: {err}")))?;
    if out.status.success() {
        return Ok(());
    }
    let reason: String = String::from_utf8_lossy(&out.stderr)
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("no reason")
        .chars()
        .filter(|c| !c.is_control())
        .take(300)
        .collect();
    Err(CoorError::Transport(format!("{what} failed: {reason}")))
}

/// Make the change in `dir`.
pub fn apply(dir: &Path, want: &Remotes, change: Change) -> Result<(), CoorError> {
    match change {
        Change::Clone => {
            let mut command = git(None, &["clone", "--quiet", "--origin", "origin"]);
            command.arg(&want.origin).arg(dir);
            run(command, "git clone")?;
            if want.upstream.is_some() {
                apply(dir, want, Change::AddUpstream)?;
            }
            Ok(())
        }
        Change::AddUpstream => {
            let upstream = want.upstream.as_deref().unwrap_or_default();
            run(
                git(Some(dir), &["remote", "add", "upstream", upstream]),
                "git remote add upstream",
            )
        }
    }
}
