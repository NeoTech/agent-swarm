//! The record step of `coor agent run` (NeoTech/agent-swarm#623): after the loop releases a left lease of a PR or its issue, it releases this agent's open ownership record there (references/ownership.md of NeoTech/Camcraft `issue-claims`); a failed release is kept and tried one more time at the next round start.

use std::time::{Duration, Instant};

use crate::error::CoorError;
use crate::issue_source::{run_program, ENV_GH};

use super::env_file as keys;
use super::record;
use super::record_owed::{self as ro, Owed};
use super::record_release::{self as rr, Ctx};
use super::run::Loop;

/// The public reason of a stop. It is a fixed text: a pause reason can
/// hold a local path or the text of a PAUSE file.
fn reason(pause: Option<&str>, when: &str) -> &'static str {
    match pause {
        Some(p) if p.starts_with("the STOP file") => "the STOP file of the agent",
        Some(p) if p.starts_with("the PAUSE file") => {
            "the PAUSE file of the agent, for example a budget stop"
        }
        Some(p) if p.starts_with("HOLD") => "a HOLD",
        Some(p) if p.starts_with("FREEZE") => "a FREEZE",
        Some(_) => "a pause of the loop",
        None if when == "at the end of the loop" => "the loop ended",
        None => "session ended",
    }
}

/// The first key of each thread that the lease keys name.
fn threads(keys: &[String]) -> Vec<(u64, &String)> {
    let mut threads: Vec<(u64, &String)> = Vec::new();
    for key in keys {
        if let Some(number) = rr::thread_of(key) {
            if threads.iter().all(|(n, _)| *n != number) {
                threads.push((number, key));
            }
        }
    }
    threads
}

impl Loop<'_> {
    /// `REPO` of agent.env; an empty text when it is not set.
    fn repo(&self) -> &str {
        self.agent_env.get(keys::REPO).unwrap_or("")
    }

    /// Run `step` with the GitHub CLI and a time limit.
    fn with_gh<T>(&self, limit: Duration, step: impl FnOnce(&Ctx<'_>) -> T) -> T {
        let program = (self.env)(ENV_GH)
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| "gh".into());
        let gh = |args: &[String], left: Duration| run_program(&program, args, left);
        step(&Ctx {
            gh: &gh,
            repo: self.repo(),
            me: &self.me,
            deadline: Instant::now() + limit,
        })
    }

    /// Read the login of `gh`. A failed read keeps the known login: a release
    /// compares it with the login of that moment.
    fn read_login(&mut self) {
        if self.repo().is_empty() {
            return;
        }
        if let Ok(login) = self.with_gh(rr::LOGIN_BUDGET, |ctx| ctx.login()) {
            self.gh_login = Some(login);
        }
    }

    /// Before the release of the left leases: write what the stop owes to the
    /// file, so that a kill at any later moment leaves it for the next start.
    /// With no `REPO` or no known login nothing is sure: the stop owes nothing.
    pub(super) fn owe_records(&mut self, keys: &[String], when: &str) -> Vec<Owed> {
        let threads = threads(keys);
        if threads.is_empty() {
            return Vec::new();
        }
        if self.gh_login.is_none() {
            self.read_login();
        }
        let repo = self.repo();
        let Some(login) = self.gh_login.as_ref().filter(|_| !repo.is_empty()) else {
            self.log.line(
                "cannot release an ownership record: REPO of agent.env or the gh login is not known",
            );
            return Vec::new();
        };
        let why = reason(self.pause_reason().as_deref(), when);
        let stopped = record::rfc3339(record::now());
        let owed: Vec<Owed> = threads
            .into_iter()
            .map(|(number, key)| Owed {
                agent: self.me.clone(),
                repo: repo.to_string(),
                login: login.clone(),
                number,
                key: key.clone(),
                reason: why.to_string(),
                stopped: stopped.clone(),
            })
            .collect();
        let mut all = self.kept_records();
        all.extend(owed.iter().cloned());
        self.write_kept(&all);
        owed
    }

    /// After the release of the left leases: release the records on the
    /// threads of the released keys. Only a failure stays in the file.
    pub(super) fn release_records(&self, mut owed: Vec<Owed>, released: &[String]) {
        if owed.is_empty() {
            return;
        }
        let mut all = self.kept_records();
        all.retain(|item| !owed.contains(item));
        let done = threads(released);
        owed.retain(|o| done.iter().any(|(number, _)| *number == o.number));
        all.extend(self.run_owed(owed));
        self.write_kept(&all);
    }

    /// At a round start: learn the login for the next stop, which can have no
    /// network, and try the kept releases one more time.
    pub(super) fn retry_records(&mut self) {
        self.read_login();
        // The file goes only after the try: a kill during the try keeps it.
        for item in self.run_owed(self.kept_records()) {
            self.log.line(&format!(
                "gave up the ownership record release on #{}: post it by hand",
                item.number
            ));
        }
        self.write_kept(&[]);
    }

    /// Do the owed releases in one time limit, with a log line for each
    /// result. The answer is the releases that failed.
    fn run_owed(&self, mut owed: Vec<Owed>) -> Vec<Owed> {
        if owed.is_empty() {
            return owed;
        }
        self.with_gh(rr::BUDGET, |ctx| {
            let login = ctx.login().map_err(|err| err.to_string());
            owed.retain(|item| {
                let result = match &login {
                    Ok(login) => ctx.release(login, item),
                    Err(err) => Err(CoorError::Transport(err.clone())),
                };
                match &result {
                    Ok(lines) => lines.iter().for_each(|line| self.log.line(line)),
                    Err(err) => self.log.line(&format!(
                        "cannot release the ownership record on #{} ({}): {err}",
                        item.number, item.key
                    )),
                }
                result.is_err()
            });
        });
        owed
    }

    fn kept_records(&self) -> Vec<Owed> {
        ro::read_owed(&self.layout.root.join(ro::PENDING_FILE)).unwrap_or_else(|err| {
            self.log.line(&format!("{err}; it is written again"));
            Vec::new()
        })
    }

    fn write_kept(&self, all: &[Owed]) {
        if let Err(err) = ro::write_owed(&self.layout.root.join(ro::PENDING_FILE), all) {
            self.log.line(&err.to_string());
        }
    }
}

#[cfg(test)]
#[path = "record_loop_tests.rs"]
mod tests;
