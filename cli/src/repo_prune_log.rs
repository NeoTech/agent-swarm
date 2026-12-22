//! The log of the branches that `coor repo prune` deletes (NeoTech/agent-swarm#530): one JSON object (RFC 8259) on each line, written to the disk before the delete, so that `coor repo restore` has each tip.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize};

use crate::error::CoorError;
use crate::repo_prune_github::is_commit;

/// The file in the settings folder.
pub const LOG_FILE: &str = "repo-prune.jsonl";

/// One branch that a run was about to delete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The time, RFC 3339 in UTC.
    pub at: String,
    pub repo: String,
    #[serde(deserialize_with = "branch_name")]
    pub branch: String,
    #[serde(deserialize_with = "commit")]
    pub tip: String,
    pub reason: String,
}

fn branch_name<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    Some(String::deserialize(from)?)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| serde::de::Error::custom("an empty branch name"))
}

fn commit<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    Some(String::deserialize(from)?)
        .filter(|tip| is_commit(tip))
        .ok_or_else(|| serde::de::Error::custom("not a full commit id"))
}

fn failed(what: &str, path: &Path, err: &std::io::Error) -> CoorError {
    CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
}

/// True when the file is not empty and its last byte is not a line end.
fn needs_line_end(file: &mut std::fs::File) -> std::io::Result<bool> {
    if file.metadata()?.len() == 0 {
        return Ok(false);
    }
    let mut last = [0_u8; 1];
    file.seek(SeekFrom::End(-1))?;
    file.read_exact(&mut last)?;
    Ok(last[0] != b'\n')
}

/// Add one entry. It is on the disk when this returns. A file that does not
/// end with a line end (an edit by hand) gets one first, so that the entry is
/// a line of its own.
pub fn append(path: &Path, entry: &Entry) -> Result<(), CoorError> {
    let mut line = serde_json::to_string(entry)
        .map_err(|err| CoorError::Io(format!("cannot write {}: {err}", path.display())))?;
    line.push('\n');
    let mut file = std::fs::File::options()
        .create(true)
        .read(true)
        .append(true)
        .open(path)
        .map_err(|err| failed("open", path, &err))?;
    if needs_line_end(&mut file).map_err(|err| failed("read", path, &err))? {
        line.insert(0, '\n');
    }
    file.write_all(line.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|err| failed("write", path, &err))
}

/// Check that each line of the log is an entry, before a run adds to it: a
/// branch in a log that `restore` refuses cannot come back. A cut last line
/// is refused too, because the next entry would put it inside the log. A log
/// that does not exist is good.
pub fn check(path: &Path) -> Result<(), CoorError> {
    match std::fs::read_to_string(path) {
        Ok(text) => entries(path, &text).map(|_| ()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(failed("read", path, &err)),
    }
}

/// What `restore` reads from the log.
pub struct Newest {
    /// The newest entry of each branch of the fork.
    pub branches: BTreeMap<String, Entry>,
    /// The number of the last line, when a write stopped in the middle of it.
    pub cut_line: Option<usize>,
}

/// The newest entry of each branch of the fork. A cut last line is left out
/// and reported: `append` failed there, so its branch was not deleted, and
/// the branches before it must still come back. Any other bad last line is an
/// error, also with no line end: an older tip must not take its place.
pub fn newest(path: &Path, fork: &str) -> Result<Newest, CoorError> {
    let bytes = std::fs::read(path).map_err(|err| failed("read", path, &err))?;
    let start = bytes
        .iter()
        .rposition(|b| *b == b'\n')
        .map_or(0, |at| at + 1);
    let (lines, last) = bytes.split_at(start);
    let (kept, cut_line) = if is_cut(last) {
        let before = lines.iter().filter(|b| **b == b'\n').count();
        (lines, Some(before + 1))
    } else {
        (&bytes[..], None)
    };
    let text = std::str::from_utf8(kept).map_err(|err| {
        let err = std::io::Error::new(std::io::ErrorKind::InvalidData, err);
        failed("read", path, &err)
    })?;
    let mut branches = BTreeMap::new();
    for entry in entries(path, text)? {
        if entry.repo.eq_ignore_ascii_case(fork) {
            branches.insert(entry.branch.clone(), entry);
        }
    }
    Ok(Newest { branches, cut_line })
}

/// True when the line is only the first part of an entry: the text ends too
/// early, and all before the end is good. The cut can be inside a character.
fn is_cut(line: &[u8]) -> bool {
    let whole = match std::str::from_utf8(line) {
        Ok(_) => line,
        Err(err) if err.error_len().is_none() => &line[..err.valid_up_to()],
        Err(_) => return false,
    };
    !line.trim_ascii().is_empty()
        && serde_json::from_slice::<Entry>(whole).is_err_and(|err| err.is_eof())
}

/// Each entry of the log text. A line that cannot be read is an error: a
/// restore must not use a log that it does not understand.
fn entries(path: &Path, text: &str) -> Result<Vec<Entry>, CoorError> {
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        found.push(serde_json::from_str(line).map_err(|_| {
            CoorError::Config(format!(
                "{}: line {} is not a log entry",
                path.display(),
                index + 1
            ))
        })?);
    }
    Ok(found)
}
