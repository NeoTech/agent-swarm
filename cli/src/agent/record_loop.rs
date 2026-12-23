//! The record step of `coor agent run` (NeoTech/agent-swarm#623): after the loop releases a left lease of a PR or its issue, it releases this agent's open ownership record there (references/ownership.md of NeoTech/Camcraft `issue-claims`); a failed post is kept and tried one more time at the next round start.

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
pub fn reason(pause: Option<&str>, when: &str) -> String {
    let text = match pause {
        Some(p) if p.starts_with("the STOP file") => "the STOP file of the agent",
        Some(p) if p.starts_with("the PAUSE file") => {
            "the PAUSE file of the agent, for example a budget stop"
        }
        Some(p) if p.starts_with("HOLD") => "a HOLD",
        Some(p) if p.starts_with("FREEZE") => "a FREEZE",
        Some(_) => "a pause of the loop",
        None if when == "at the end of the loop" => "the loop ended",
        None => "session ended",
    };
    text.to_string()
}

/// The releases that a list of released keys owes, one for each thread, for
/// the agent `me` in the repository `repo`.
pub fn owed_for(keys: &[String], reason: &str, me: &str, repo: &str) -> Vec<Owed> {
    let mut owed: Vec<Owed> = Vec::new();
    for key in keys {
        let Some(number) = rr::thread_of(key) else {
            continue;
        };
        if owed.iter().all(|o| o.number != number) {
            owed.push(Owed {
                agent: me.to_string(),
                repo: repo.to_string(),
                login: None,
                number,
                key: key.clone(),
                reason: reason.to_string(),
                records: None,
                stopped: None,
            });
        }
    }
    owed
}

/// Add the failed releases of a stop to the kept ones. The time of the stop
/// bounds the retry when the thread was not read. Two stops on one thread
/// stay two entries, because each covers only its own records.
pub fn keep(all: &mut Vec<Owed>, failed: Vec<Owed>, stopped: &str) {
    for mut item in failed {
        item.stopped = Some(stopped.to_string());
        if !all.contains(&item) {
            all.push(item);
        }
    }
}

/// Do each owed release in one time limit. The answer is the releases that
/// failed, with the error of each.
pub fn settle(ctx: &Ctx<'_>, owed: Vec<Owed>) -> Vec<(Owed, CoorError)> {
    if owed.is_empty() {
        return Vec::new();
    }
    let login = match ctx.login() {
        Ok(login) => login,
        Err(err) => {
            let text = err.to_string();
            return owed
                .into_iter()
                .map(|o| (o, CoorError::Transport(text.clone())))
                .collect();
        }
    };
    let mut failed = Vec::new();
    for mut item in owed {
        if let Err(err) = ctx.release(&login, &mut item) {
            failed.push((item, err));
        }
    }
    failed
}

/// What one stop owes, and its UTC time.
pub(super) struct Stop {
    owed: Vec<Owed>,
    time: String,
}

impl Loop<'_> {
    fn gh_program(&self) -> String {
        (self.env)(ENV_GH)
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| "gh".into())
    }

    /// `REPO` of agent.env, when it has a value.
    fn repo(&self) -> Option<&str> {
        self.agent_env.get(keys::REPO).filter(|r| !r.is_empty())
    }

    /// Run the owed releases; log each failure and answer the failed ones.
    fn run_owed(&self, owed: Vec<Owed>) -> Vec<Owed> {
        if owed.is_empty() {
            return owed;
        }
        let Some(repo) = self.repo() else {
            self.log
                .line("cannot release the ownership records: agent.env has no REPO");
            return owed;
        };
        let program = self.gh_program();
        let gh = |args: &[String], left: Duration| run_program(&program, args, left);
        let ctx = Ctx {
            gh: &gh,
            repo,
            me: &self.me,
            deadline: Instant::now() + rr::BUDGET,
        };
        let failed = settle(&ctx, owed);
        failed
            .into_iter()
            .map(|(item, err)| {
                self.log.line(&format!(
                    "cannot release the ownership record on #{} ({}): {err}",
                    item.number, item.key
                ));
                item
            })
            .collect()
    }

    /// Before the release of the left leases: write what the stop owes to the
    /// file. A kill at any later moment leaves the entry for the next start.
    pub(super) fn owe_records(&self, keys: &[String], when: &str) -> Stop {
        let why = reason(self.pause_reason().as_deref(), when);
        // With no REPO the entry names the channel, the default of REPO.
        let repo = self
            .repo()
            .unwrap_or_else(|| self.client.channel().as_str());
        let stop = Stop {
            owed: owed_for(keys, &why, &self.me, repo),
            time: record::rfc3339(record::now()),
        };
        if !stop.owed.is_empty() {
            let mut all = self.kept_records();
            keep(&mut all, stop.owed.clone(), &stop.time);
            self.write_kept(&all);
        }
        stop
    }

    /// After the release of the left leases: release the open records of this
    /// agent on the threads of the released keys. Only a failure stays in the
    /// file for the next round start.
    pub(super) fn release_records(&self, stop: Stop, released: &[String]) {
        if stop.owed.is_empty() {
            return;
        }
        let mut written = Vec::new();
        keep(&mut written, stop.owed.clone(), &stop.time);
        let mut owed = stop.owed;
        owed.retain(|o| {
            released
                .iter()
                .any(|key| rr::thread_of(key) == Some(o.number))
        });
        let failed = self.run_owed(owed);
        let mut all = self.kept_records();
        all.retain(|item| !written.contains(item));
        let again = !failed.is_empty();
        keep(&mut all, failed, &stop.time);
        if self.write_kept(&all) && again {
            self.log
                .line("the next round start tries the ownership record release again");
        }
    }

    fn kept_records(&self) -> Vec<Owed> {
        ro::read_owed(&self.layout.root.join(ro::PENDING_FILE)).unwrap_or_else(|err| {
            self.log.line(&format!("{err}; it is written again"));
            Vec::new()
        })
    }

    /// Write the file of the kept releases. False after a logged failure.
    fn write_kept(&self, all: &[Owed]) -> bool {
        let result = ro::write_owed(&self.layout.root.join(ro::PENDING_FILE), all);
        if let Err(err) = &result {
            self.log.line(&format!("{err}"));
        }
        result.is_ok()
    }

    /// The one more try of the failed releases, at a round start (#623).
    /// The thread is read again first, so a post that did arrive is not
    /// posted again. A second failure is a log line for a person.
    pub(super) fn retry_records(&self) {
        let path = self.layout.root.join(ro::PENDING_FILE);
        let owed = match ro::read_owed(&path) {
            Ok(owed) if owed.is_empty() => return,
            Ok(owed) => owed,
            Err(err) => {
                self.log.line(&format!("{err}; the file is removed"));
                Vec::new()
            }
        };
        // The file goes only after the try: a kill during the try keeps it,
        // and the next try reads the thread first, so it never posts twice.
        for item in self.run_owed(owed) {
            self.log.line(&format!(
                "gave up the ownership record release on #{}: post it by hand",
                item.number
            ));
        }
        self.write_kept(&[]);
    }
}

#[cfg(test)]
#[path = "record_loop_tests.rs"]
mod tests;
