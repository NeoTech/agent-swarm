//! The stored state of `coor digest --mine` (NeoTech/agent-swarm#421): for each repository and author, the time of the last run, the PRs that were open then and the change keys of the last minutes, in `<settings folder>/digest-mine.json` (JSON, RFC 8259), written through a temporary file and a rename.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cursor::create_private_dir;
use crate::error::CoorError;

/// The file in the settings folder of the agent.
pub const STATE_FILE: &str = "digest-mine.json";
/// The version of the file layout.
const VERSION: u32 = 1;

/// What one run saw of one open PR.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenPr {
    pub title: String,
    pub head: String,
    pub base: String,
    pub mergeable: String,
}

/// The last run for one repository and one author.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastRun {
    /// The time of the run, in seconds since 1970 (UTC).
    pub at: i64,
    /// The open PRs of the author at that time, by number.
    pub prs: BTreeMap<u64, SeenPr>,
    /// The keys of the changes that the run listed in its last minutes. The
    /// next run reads these minutes again (GitHub can show an event late)
    /// and does not list a key twice.
    #[serde(default)]
    pub seen: BTreeSet<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct StateFile {
    version: u32,
    #[serde(default)]
    runs: BTreeMap<String, LastRun>,
}

/// The key of one repository and author, in lower case (GitHub names do
/// not depend on the case).
pub fn key(repo: &str, author: &str) -> String {
    format!(
        "{} {}",
        repo.to_ascii_lowercase(),
        author.to_ascii_lowercase()
    )
}

fn io_error(what: &str, path: &Path, err: &std::io::Error) -> CoorError {
    CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
}

fn read_file(path: &Path) -> Result<StateFile, CoorError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(StateFile::default()),
        Err(err) => return Err(io_error("read", path, &err)),
    };
    let file: StateFile = serde_json::from_str(&text).map_err(|err| {
        CoorError::Config(format!(
            "{} is not valid ({err}); move it aside to start again with the last 24 hours",
            path.display()
        ))
    })?;
    if file.version != VERSION {
        return Err(CoorError::Config(format!(
            "{} has version {}, this coor reads version {VERSION}",
            path.display(),
            file.version
        )));
    }
    Ok(file)
}

/// The path of the state file of this settings folder.
pub fn path(home: &Path) -> PathBuf {
    crate::session_folders::state_file(home, STATE_FILE)
}

/// The last run for this key, if there is one. A file that cannot be read
/// is an error: the command must not guess where it was.
pub fn load(home: &Path, key: &str) -> Result<Option<LastRun>, CoorError> {
    Ok(read_file(&path(home))?.runs.remove(key))
}

/// Store the run for this key and keep the runs of the other keys. The
/// write goes to a temporary file that then replaces the state file, so a
/// crash leaves the old or the new state.
pub fn save(home: &Path, key: &str, run: LastRun) -> Result<(), CoorError> {
    create_private_dir(home)?;
    let path = path(home);
    let mut file = read_file(&path)?;
    file.version = VERSION;
    file.runs.insert(key.to_string(), run);
    let text = serde_json::to_string_pretty(&file)
        .map_err(|err| CoorError::Io(format!("cannot write {}: {err}", path.display())))?;
    let mut tmp = path.clone().into_os_string();
    tmp.push(format!(".tmp{}", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let written = (|| -> std::io::Result<()> {
        let mut out = std::fs::File::create(&tmp)?;
        out.write_all(text.as_bytes())?;
        out.write_all(b"\n")?;
        out.sync_all()?;
        std::fs::rename(&tmp, &path)
    })();
    if let Err(err) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(io_error("write", &path, &err));
    }
    Ok(())
}
