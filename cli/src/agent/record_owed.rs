//! The kept releases of ownership records of NeoTech/agent-swarm#623: what one failed release owes, whose it is, which records its retry covers, and the file in the agent folder (GitHub REST docs, "Issue comments", for the times).

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::CoorError;

use super::record_release::Open;

/// The file of the releases that failed; the next round start tries again.
pub const PENDING_FILE: &str = "record-release.json";

/// One release that the loop owes. `agent`, `repo` and `login` say whose it
/// is: the settings of the agent folder can change before the retry.
/// `records` and `stopped` bound a retry to the records of the stop: a
/// record that this agent writes later is never released by it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owed {
    pub agent: String,
    pub repo: String,
    /// The GitHub login of the stop; `None` when its read failed.
    pub login: Option<String>,
    pub number: u64,
    pub key: String,
    pub reason: String,
    /// The URLs of the open records at the stop; `None` until the thread is read.
    pub records: Option<Vec<String>>,
    /// The UTC time of the stop, set when the release failed. It is the bound
    /// when the thread was not read at the stop.
    pub stopped: Option<String>,
}

/// Does a release cover a record?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    Yes,
    No,
    /// The record is of the same second as the stop: before or after it.
    Unclear,
}

impl Owed {
    /// Refuse a release of a different agent, repository or login. The first
    /// good login is kept in the entry.
    pub fn check_identity(&mut self, repo: &str, me: &str, login: &str) -> Result<(), CoorError> {
        let kept = self.login.get_or_insert_with(|| login.to_string());
        let same = self.agent == me
            && self.repo.eq_ignore_ascii_case(repo)
            && kept.eq_ignore_ascii_case(login);
        if same {
            return Ok(());
        }
        Err(CoorError::Config(format!(
            "the release is of agent {} with login {kept} in {}, not of agent {me} with login {login} in {repo}",
            self.agent, self.repo
        )))
    }

    /// Was the record open at the stop?
    pub fn covers(&self, open: &Open) -> Cover {
        let yes = match (&self.records, &self.stopped) {
            (Some(urls), _) => urls.contains(&open.url),
            // Both are RFC 3339 texts in UTC with whole seconds.
            (None, Some(stopped)) if open.created == *stopped => return Cover::Unclear,
            (None, Some(stopped)) => open.created < *stopped,
            (None, None) => true,
        };
        if yes {
            Cover::Yes
        } else {
            Cover::No
        }
    }
}

/// The releases that the file owes; a missing file owes none.
pub fn read_owed(path: &Path) -> Result<Vec<Owed>, CoorError> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str::<Value>(&text)
            .and_then(serde_json::from_value)
            .map_err(|err| CoorError::Config(format!("{} is not valid: {err}", path.display()))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(CoorError::Io(format!(
            "cannot read {}: {err}",
            path.display()
        ))),
    }
}

/// Write the owed releases (no file for none): a new file, then a rename.
pub fn write_owed(path: &Path, owed: &[Owed]) -> Result<(), CoorError> {
    let io = |err: std::io::Error| CoorError::Io(format!("cannot write {}: {err}", path.display()));
    if owed.is_empty() {
        return match std::fs::remove_file(path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(io(err)),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_string_pretty(owed)
        .map_err(|err| CoorError::Io(format!("cannot write {}: {err}", path.display())))?;
    let new = path.with_extension("json.new");
    std::fs::write(&new, text + "\n").map_err(io)?;
    std::fs::rename(&new, path).map_err(io)
}
