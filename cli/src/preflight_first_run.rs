//! The first run of a tool for `coor preflight` under `coor wrap` (NeoTech/agent-swarm#541): a Codex folder with no session file cannot get one before the tool runs, so this one kind of unknown usage can pass; format in docs/protocol.md, section 25.

use std::fmt;
use std::path::Path;

use crate::preflight::{Level, Outcome};
use crate::preflight_checks::Check;

/// The option of `coor preflight` (without `--`) that lets [`pass`] run.
/// Only `coor wrap` gives it.
pub const OPTION: &str = "allow-no-session";

/// The stdout line before the result line when a check passed with no usage.
/// It is printed only with [`OPTION`].
pub const LINE: &str = "USAGE no-session-yet";

/// The reason text of a Codex folder with no session file to read.
pub const NO_SESSION_FILE: &str = "no codex session file";

/// Session folders are `<year>/<month>/<day>`. A deeper folder is not known.
const MAX_DEPTH: u8 = 3;

/// Why the usage of a file profile is unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unknown {
    /// The tool has made no session file yet.
    NoSessionYet,
    Other(String),
}

impl From<String> for Unknown {
    fn from(why: String) -> Unknown {
        Unknown::Other(why)
    }
}

impl fmt::Display for Unknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Unknown::NoSessionYet => NO_SESSION_FILE,
            Unknown::Other(why) => why,
        })
    }
}

/// True when coor read the whole session folder and it has no session file,
/// or when the folder does not exist. An entry that coor cannot read, a link
/// and a session file in a place that coor does not know give false: the tool
/// can have run then.
pub fn proves_no_session(sessions: &Path) -> bool {
    match std::fs::symlink_metadata(sessions) {
        Err(err) => err.kind() == std::io::ErrorKind::NotFound,
        Ok(_) => has_no_file(sessions, 0),
    }
}

fn has_no_file(dir: &Path, depth: u8) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries {
        let Ok(entry) = entry else { return false };
        let Ok(kind) = entry.file_type() else {
            return false;
        };
        let session = entry.file_name().to_string_lossy().contains(".jsonl");
        if session || kind.is_symlink() {
            return false;
        }
        if kind.is_dir() && (depth >= MAX_DEPTH || !has_no_file(&entry.path(), depth + 1)) {
            return false;
        }
    }
    true
}

/// Let a check with no session file yet pass: its `WAIT` becomes `READY full`.
/// A level that `unknown_action` gives stays. The answer is true when the
/// check is such a check.
pub fn pass(check: &mut Check) -> bool {
    if check.no_session_yet && matches!(check.outcome, Outcome::Wait { .. }) {
        check.outcome = Outcome::Ready(Level::Full);
    }
    check.no_session_yet
}

/// True when the stdout of `coor preflight` has [`LINE`].
pub fn is_marked(stdout: &str) -> bool {
    stdout.lines().any(|line| line == LINE)
}
