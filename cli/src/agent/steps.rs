//! The steps that `coor agent init` (NeoTech/agent-swarm#329) and `coor agent new --mode wrap` (#497) share: the saved values of the settings file, the clone settings, the new token, the old message position, the clone and the summary line.

use std::io::Read;
use std::path::Path;

use crate::channel::Channel;
use crate::error::CoorError;
use crate::settings::Settings;

use super::broker::{self, NewToken};
use super::env_file::{self as keys, AgentEnv};
use super::git::{self, Remotes};
use super::init::{Report, GITHUB};

/// A value of agent.env or wrap.env that is set and not empty.
pub(super) fn saved(env: Option<&AgentEnv>, key: &str) -> Option<String> {
    env.and_then(|e| e.get(key))
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// The repository, the fork and the clone base of a clone.
pub(super) struct CloneSpec {
    pub repo: Channel,
    pub fork: Option<Channel>,
    pub base: String,
}

impl CloneSpec {
    /// The flags, then the saved keys REPO, FORK and GIT_BASE; the
    /// repository defaults to `channel`, the base to GitHub.
    pub(super) fn of(
        (repo, fork, base): (Option<&Channel>, Option<&Channel>, Option<&String>),
        old: Option<&AgentEnv>,
        channel: &Channel,
    ) -> Result<CloneSpec, CoorError> {
        let repo_of = |flag: Option<&Channel>, key| match flag {
            Some(repo) => Ok(Some(repo.clone())),
            None => saved(old, key)
                .map(|name| Channel::option(key, &name))
                .transpose(),
        };
        let base = base
            .cloned()
            .map(Ok)
            .or_else(|| saved(old, keys::GIT_BASE).map(|b| super::init_args::git_base(&b)))
            .transpose()?
            .unwrap_or_else(|| GITHUB.to_string());
        Ok(CloneSpec {
            repo: repo_of(repo, keys::REPO)?.unwrap_or_else(|| channel.clone()),
            fork: repo_of(fork, keys::FORK)?,
            base,
        })
    }

    /// The remotes that the clone must have.
    pub(super) fn remotes(&self) -> Remotes {
        Remotes {
            origin: git::url(&self.base, self.fork.as_ref().unwrap_or(&self.repo)),
            upstream: self.fork.as_ref().map(|_| git::url(&self.base, &self.repo)),
        }
    }

    /// The REPO, FORK and GIT_BASE values of the settings file.
    pub(super) fn keys(&self) -> [(&'static str, String); 3] {
        [
            (keys::REPO, self.repo.as_str().to_string()),
            (
                keys::FORK,
                self.fork.as_ref().map_or("", |f| f.as_str()).to_string(),
            ),
            (keys::GIT_BASE, self.base.clone()),
        ]
    }
}

/// The token of `--token-stdin` or `--token-file`, checked with the broker
/// before a write.
pub(super) fn new_token(
    (token_stdin, token_file): (bool, Option<&str>),
    settings: &Settings,
    stdin: &mut dyn Read,
) -> Result<Option<NewToken>, CoorError> {
    Ok(match (token_stdin, token_file) {
        (true, _) => Some(broker::stdin_token(settings, stdin)?),
        (false, Some(file)) => Some(super::token_file::file_token(settings, Path::new(file))?),
        (false, None) => None,
    })
}

/// The message position of `--from-cursor`, read before a write.
pub(super) fn carried(
    from_cursor: Option<&str>,
    settings: &Settings,
    check: bool,
) -> Result<Option<super::start::Carried>, CoorError> {
    from_cursor
        .map(|dir| super::start::carried(dir, settings, check))
        .transpose()
}

/// Make the clone in `dir` match `remotes`.
pub(super) fn ensure_clone(
    dir: &Path,
    remotes: &Remotes,
    report: &mut Report,
) -> Result<(), CoorError> {
    for change in git::drift(dir, remotes)? {
        let what = match change {
            git::Change::Clone => format!("clone {} into {}", remotes.origin, dir.display()),
            git::Change::AddUpstream => format!("add the remote upstream to {}", dir.display()),
        };
        if report.change(what)? {
            git::apply(dir, remotes, change)?;
        }
    }
    Ok(())
}

/// The last line of a run. A setting problem (init only) is not a change.
pub(super) fn summary(
    name: &str,
    root: &Path,
    check: bool,
    count: usize,
    problems: usize,
) -> String {
    let root = root.display();
    let total = if check { count + problems } else { count };
    match (check, total) {
        (true, 0) => format!("agent {name}: no drift in {root}"),
        (true, _) if problems > 0 => format!(
            "agent {name}: {count} differences and {} in {root}",
            super::soak_report::count(problems, "setting problem")
        ),
        (true, n) => format!("agent {name}: {n} differences in {root}"),
        (false, 0) => format!("agent {name}: nothing to change in {root}"),
        (false, n) => format!("agent {name}: {n} changes in {root}"),
    }
}
