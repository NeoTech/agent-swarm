//! The broker answer of `GET /process` (NeoTech/agent-swarm#517).

use serde_json::Value;

use crate::error::CoorError;
use crate::message;

use super::{MAX_FILES, MAX_MISSED, MAX_PATH, MAX_SUMMARY};

/// The process version of one channel, as `GET .../process` returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ProcessView {
    pub version: Option<u32>,
    pub commit: Option<String>,
    pub files: Vec<String>,
    pub summary: String,
    pub set_at: Option<String>,
    pub process_read: Option<u32>,
    pub behind: bool,
    /// The files of each version above the read of this agent, the newest change first.
    pub missed: Vec<String>,
    /// True when `missed` cannot be complete: this agent reloads every process document.
    pub missed_all: bool,
}

/// What an agent that is behind reads again.
fn reload(view: &ProcessView) -> String {
    let files = if view.missed.is_empty() {
        "(none)".into()
    } else {
        view.missed.join("\n")
    };
    if view.missed_all {
        format!(
            "Re-read AGENTS.md and every process document of the repository in full: the broker cannot \
name each file that changed since your read. Files that it can name:\n{files}"
        )
    } else {
        format!("Files that changed since your read:\n{files}")
    }
}

/// The text that `coor agent run` adds when this agent is behind the channel version.
pub(super) fn notice(view: &ProcessView) -> String {
    let read = view
        .process_read
        .map(|n| n.to_string())
        .unwrap_or_else(|| "none".into());
    let version = view
        .version
        .map(|n| n.to_string())
        .unwrap_or_else(|| "?".into());
    let commit = view.commit.as_deref().unwrap_or("(none)");
    format!(
        "Process version {version} is newer than the version you last read ({read}).\n\
Commit: {commit}\n\
Summary of the last change: {summary}\n\
{reload}\n\
Re-read them before you take a lease. Then run `coor process read --version {version}`. \
Say process version {version} in your STATUS line.",
        summary = view.summary,
        reload = reload(view),
    )
}

/// The text of `coor process` with no subcommand.
pub(super) fn render(view: &ProcessView) -> String {
    let Some(version) = view.version else {
        return "Process version: none\n".into();
    };
    let read = match view.process_read {
        Some(n) if !view.behind => format!("{n}"),
        Some(n) => format!("{n} (behind)"),
        None => "none (behind)".into(),
    };
    let files = if view.files.is_empty() {
        "(none)".into()
    } else {
        view.files.join(", ")
    };
    let missed = if view.behind {
        format!("{}\n", reload(view))
    } else {
        String::new()
    };
    format!(
        "Process version: {version}\nCommit: {commit}\nFiles: {files}\nSummary: {summary}\nSet at: {set_at}\nYour read: {read}\n{missed}",
        commit = view.commit.as_deref().unwrap_or("(none)"),
        summary = view.summary,
        set_at = view.set_at.as_deref().unwrap_or("(none)"),
    )
}

fn bad() -> CoorError {
    CoorError::Protocol("invalid process version answer".into())
}

fn version_of(value: &Value) -> Result<Option<u32>, CoorError> {
    match value {
        Value::Null => Ok(None),
        Value::Number(n) => {
            let n = n
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(bad)?;
            if (1..=super::MAX_VERSION).contains(&n) {
                Ok(Some(n))
            } else {
                Err(bad())
            }
        }
        _ => Err(bad()),
    }
}

/// A list of at most `max` paths.
fn paths_of(value: &Value, max: usize) -> Result<Vec<String>, CoorError> {
    let files = value.as_array().ok_or_else(bad)?;
    if files.len() > max {
        return Err(bad());
    }
    files
        .iter()
        .map(|file| file.as_str().filter(|p| is_path(p)).map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(bad)
}

/// Validate the answer of the broker at the edge.
pub(super) fn parse(value: &Value) -> Result<ProcessView, CoorError> {
    let version = version_of(&value["version"])?;
    let commit = match &value["commit"] {
        Value::Null => None,
        Value::String(text) if is_commit(text) => Some(text.clone()),
        _ => return Err(bad()),
    };
    let paths = paths_of(&value["files"], MAX_FILES)?;
    let summary = value["summary"]
        .as_str()
        .filter(|s| is_summary(s))
        .ok_or_else(bad)?
        .to_owned();
    let set_at = match &value["set_at"] {
        Value::Null => None,
        Value::String(text) if !text.is_empty() && text.len() <= 40 && text.is_ascii() => {
            Some(text.clone())
        }
        _ => return Err(bad()),
    };
    let process_read = version_of(&value["process_read"])?;
    let behind = value["process_behind"].as_bool().ok_or_else(bad)?;
    let missed = paths_of(&value["missed_files"], MAX_MISSED)?;
    let missed_all = value["missed_all"].as_bool().ok_or_else(bad)?;
    if !behind && (missed_all || !missed.is_empty()) {
        return Err(bad());
    }
    if version.is_none()
        && (commit.is_some()
            || !paths.is_empty()
            || !summary.is_empty()
            || set_at.is_some()
            || behind)
    {
        return Err(bad());
    }
    Ok(ProcessView {
        version,
        commit,
        files: paths,
        summary,
        set_at,
        process_read,
        behind,
        missed,
        missed_all,
    })
}

pub(super) fn is_commit(text: &str) -> bool {
    (7..=64).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(super) fn is_path(text: &str) -> bool {
    text.len() <= MAX_PATH && regex_path(text)
}

fn regex_path(text: &str) -> bool {
    // A relative path of letters, digits, '.', '_' and '-'. `..` is refused. The broker checks the same set.
    if text.is_empty() || text.starts_with('/') || text.contains('\0') {
        return false;
    }
    let mut parts = text.split('/');
    let ok_part = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    };
    parts.all(ok_part)
}

pub(super) fn is_summary(text: &str) -> bool {
    // The broker counts UTF-16 units, so a summary that it accepts is valid here too.
    text.encode_utf16().count() <= MAX_SUMMARY
        && !text
            .chars()
            .any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}')
        && !message::contains_token(text)
}
