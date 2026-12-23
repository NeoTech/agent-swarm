//! The log of the branches that `coor repo prune` deletes (NeoTech/agent-swarm#530): one JSON object (RFC 8259) on each line, written to the disk before the delete, so that `coor repo restore` has each tip.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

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

/// Open the log to read it and to add to it. A log that does not exist is made.
fn open_log(path: &Path) -> Result<std::fs::File, CoorError> {
    std::fs::File::options()
        .create(true)
        .read(true)
        .append(true)
        .open(path)
        .map_err(|err| failed("open", path, &err))
}

/// Hold the deletes of this log until the returned file closes (#578). One
/// run at a time reads a branch again, writes its entry and deletes it. If
/// not, a slow run can add an old tip after the entry of a real delete, and
/// `restore` takes the newest entry.
///
/// The lock is on the log itself, so each path to the log (a symbolic link, a
/// hard link) gives the same lock. On Windows a locked log cannot be read:
/// there the lock is the file `<log>.lock` next to the real log. It stays on
/// the disk, because a second run can wait for it.
pub fn hold_deletes(log: &Path) -> Result<std::fs::File, CoorError> {
    // First, so that a link to a log that does not exist yet has a target.
    let opened = open_log(log)?;
    let (file, path) = if cfg!(windows) {
        let real = log
            .canonicalize()
            .map_err(|err| failed("find", log, &err))?;
        let mut path = real.into_os_string();
        path.push(".lock");
        let path = PathBuf::from(path);
        let file = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|err| failed("open", &path, &err))?;
        (file, path)
    } else {
        (opened, log.to_path_buf())
    };
    file.lock().map_err(|err| failed("lock", &path, &err))?;
    Ok(file)
}

/// The text of the open log.
fn read_all(file: &mut std::fs::File) -> std::io::Result<String> {
    let mut text = String::new();
    file.seek(SeekFrom::Start(0))?;
    file.read_to_string(&mut text)?;
    Ok(text)
}

/// Add one entry. It is on the disk when this returns. A file that does not
/// end with a line end (an edit by hand) gets one first, so that the entry is
/// a line of its own.
///
/// Two runs can use one log. The caller holds `hold_deletes`, so one of them
/// writes at a time. This takes no lock of its own: it would wait for the lock
/// of the caller. The log is checked again here: a write of the other run can
/// have stopped in the middle of a line after `check`. Each error here is
/// `Io`, which stops the run before the delete.
pub fn append(path: &Path, entry: &Entry) -> Result<(), CoorError> {
    let mut line = serde_json::to_string(entry)
        .map_err(|err| CoorError::Io(format!("cannot write {}: {err}", path.display())))?;
    line.push('\n');
    let mut file = open_log(path)?;
    let text = read_all(&mut file).map_err(|err| failed("read", path, &err))?;
    entries(path, &text).map_err(|err| CoorError::Io(err.to_string()))?;
    if !text.is_empty() && !text.ends_with('\n') {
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
    let text = match std::str::from_utf8(line) {
        Ok(text) => text.to_string(),
        // The first bytes of a character count as one that is not ASCII, so
        // that they are seen in a tip (#578).
        Err(err) if err.error_len().is_none() => {
            let good = String::from_utf8_lossy(&line[..err.valid_up_to()]);
            format!("{good}{}", char::REPLACEMENT_CHARACTER)
        }
        Err(_) => return false,
    };
    !text.trim().is_empty()
        && serde_json::from_str::<Entry>(&text).is_err_and(|err| err.is_eof())
        && can_become_an_entry(&text)
}

/// The texts that end a cut line, one for each place where a write can stop:
/// in a value, in a name, after a name, after a colon, after a comma, and
/// after a value or the first brace. `append` writes only strings, so a value
/// that starts in a different way (`n` of `null`, `-`) has no end (#578).
const ENDS: [&str; 6] = ["\"}", "\":\"\"}", ":\"\"}", "\"\"}", "\"\":\"\"}", "}"];
/// In a string, the line can also stop after a backslash or inside `\u0000`.
const ESCAPES: [&str; 6] = ["", "\\", "0", "00", "000", "0000"];

/// False when no end makes the line an object, or when the line stops inside
/// a tip that is already not the start of a commit id. The check of `Entry`
/// sees a tip only when its text has an end, so this gives it one first.
fn can_become_an_entry(line: &str) -> bool {
    let ended = ENDS.iter().find_map(|end| {
        ESCAPES.iter().find_map(|escape| {
            let whole = format!("{line}{escape}{end}");
            serde_json::from_str::<BTreeMap<String, String>>(&whole).ok()
        })
    });
    ended.is_some_and(|fields| {
        fields.get("tip").is_none_or(|tip| {
            tip.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                && (tip.len() < 64 || is_commit(tip))
        })
    })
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
