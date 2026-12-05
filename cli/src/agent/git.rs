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
    let reason = reason(&String::from_utf8_lossy(&out.stderr));
    // Not `Transport`: its text starts with "connection failed", and a git
    // failure is often a missing repository or a refused key.
    Err(CoorError::Io(format!("{what} failed: {reason}")))
}

/// The reason in the stderr of git, short and on one line. git puts the
/// cause first (`fatal: ... does not appear to be a git repository`,
/// `ssh: Could not resolve hostname ...`) and a generic hint last, so the
/// lines before the hint are kept, joined with `; `. The user and password
/// part of each URL is replaced with `***`, and the text has at most 300
/// characters.
fn reason(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("hint:"))
        .collect();
    let cause: Vec<&str> = lines
        .iter()
        .copied()
        .take_while(|line| !line.starts_with("Please make sure you have the correct access rights"))
        .collect();
    let picked = if cause.is_empty() { lines } else { cause };
    let joined = if picked.is_empty() {
        "no reason".to_string()
    } else {
        picked.join("; ")
    };
    let clean: Vec<char> = redact_userinfo(&joined)
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let mut text: String = clean.iter().take(300).collect();
    if clean.len() > 300 {
        text.push_str("...");
    }
    text
}

/// Replace the `user:password@` part of each `scheme://` address in `text`.
fn redact_userinfo(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| c == '/' || c == '\'' || c == '"' || c.is_whitespace())
            .unwrap_or(tail.len());
        let authority = &tail[..end];
        match authority.rfind('@') {
            Some(user_end) => {
                out.push_str("***");
                out.push_str(&authority[user_end..]);
            }
            None => out.push_str(authority),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_keeps_the_cause_and_drops_the_hint() {
        let missing = "fatal: '/x/NeoTech/Camcraft.git' does not appear to be a git repository\n\
                       fatal: Could not read from remote repository.\n\n\
                       Please make sure you have the correct access rights\n\
                       and the repository exists.\n";
        assert_eq!(
            reason(missing),
            "fatal: '/x/NeoTech/Camcraft.git' does not appear to be a git repository; \
             fatal: Could not read from remote repository."
        );
        let ssh = "ssh: Could not resolve hostname h.test: no such host\r\n\
                   fatal: Could not read from remote repository.\n\n\
                   Please make sure you have the correct access rights\nand the repository exists.\n";
        assert!(reason(ssh).starts_with("ssh: Could not resolve hostname h.test"));
        assert!(!reason(ssh).contains("access rights"));
        assert_eq!(reason("hint: only a hint\n"), "no reason");
        assert_eq!(reason(""), "no reason");
    }

    #[test]
    fn the_reason_is_short_one_line_and_hides_url_credentials() {
        let text = "fatal: unable to access 'https://bot:ghp_secret@h.test/o/r.git/': 403\n";
        let got = reason(text);
        assert!(
            !got.contains("ghp_secret") && !got.contains("bot:"),
            "{got}"
        );
        assert!(got.contains("https://***@h.test/o/r.git/"), "{got}");
        let long = format!("fatal: {}\n", "x\u{7}".repeat(400));
        let got = reason(&long);
        assert!(got.chars().count() <= 303 && got.ends_with("..."), "{got}");
        assert!(!got.chars().any(char::is_control));
    }
}
