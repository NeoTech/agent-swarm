//! The record step of `coor agent run` (NeoTech/agent-swarm#623): after the loop releases a left lease of a PR or its issue, it releases this agent's open ownership record there (references/ownership.md of NeoTech/Camcraft `issue-claims`); a failed post is kept and tried one more time at the next round start.

use std::time::{Duration, Instant};

use crate::error::CoorError;
use crate::issue_source::{run_program, ENV_GH};

use super::env_file as keys;
use super::record;
use super::record_release::{self as rr, Ctx, Owed};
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

/// The releases that a list of released keys owes, one for each thread.
pub fn owed_for(keys: &[String], reason: &str) -> Vec<Owed> {
    let mut owed: Vec<Owed> = Vec::new();
    for key in keys {
        let Some(number) = rr::thread_of(key) else {
            continue;
        };
        if owed.iter().all(|o| o.number != number) {
            owed.push(Owed {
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

impl Loop<'_> {
    fn gh_program(&self) -> String {
        (self.env)(ENV_GH)
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| "gh".into())
    }

    /// Run the owed releases; log each failure and answer the failed ones.
    fn run_owed(&self, owed: Vec<Owed>) -> Vec<Owed> {
        if owed.is_empty() {
            return owed;
        }
        let Some(repo) = self.agent_env.get(keys::REPO).filter(|r| !r.is_empty()) else {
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

    /// After the release of left leases: release the open records of this
    /// agent on their threads. A failure is kept for the next round start.
    pub(super) fn release_records(&self, released: &[String], when: &str) {
        let stopped = record::rfc3339(record::now());
        let why = reason(self.pause_reason().as_deref(), when);
        let failed = self.run_owed(owed_for(released, &why));
        if failed.is_empty() {
            return;
        }
        let path = self.layout.root.join(rr::PENDING_FILE);
        let mut all = rr::read_owed(&path).unwrap_or_else(|err| {
            self.log.line(&format!("{err}; it is written again"));
            Vec::new()
        });
        keep(&mut all, failed, &stopped);
        match rr::write_owed(&path, &all) {
            Ok(()) => self
                .log
                .line("the next round start tries the ownership record release again"),
            Err(err) => self.log.line(&format!("{err}")),
        }
    }

    /// The one more try of the failed releases, at a round start (#623).
    /// The thread is read again first, so a post that did arrive is not
    /// posted again. A second failure is a log line for a person.
    pub(super) fn retry_records(&self) {
        let path = self.layout.root.join(rr::PENDING_FILE);
        let owed = match rr::read_owed(&path) {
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
        if let Err(err) = rr::write_owed(&path, &[]) {
            self.log.line(&format!("{err}"));
        }
    }
}

#[cfg(test)]
#[path = "record_loop_tests.rs"]
mod tests;
