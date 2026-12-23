//! The kept releases of ownership records of NeoTech/agent-swarm#623: what a stop owes, whose it is, and the file in the agent folder (the times are RFC 3339 texts in UTC, as in the GitHub REST docs, "Issue comments").

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::CoorError;

/// The file of the owed releases; the next round start tries them again.
pub const PENDING_FILE: &str = "record-release.json";

/// The release that a stop owes on one thread. `agent`, `repo` and `login`
/// are those of the stop: the settings can change before the retry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owed {
    pub agent: String,
    pub repo: String,
    pub login: String,
    pub number: u64,
    pub key: String,
    pub reason: String,
    /// The UTC time of the stop: a record that is not older is not covered.
    pub stopped: String,
}

/// The releases that the file owes; a missing file owes none.
pub fn read_owed(path: &Path) -> Result<Vec<Owed>, CoorError> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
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
