//! The file usage sources of `coor preflight --tool` (NeoTech/agent-swarm#506): the `rate_limits` lines of the Codex session files and the shared fail-closed rules of the file profiles (size limit, maximum age); format in docs/protocol.md, section 25.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde_json::Value;

use crate::preflight::{Level, Outcome};
use crate::preflight_checks::Check;
use crate::preflight_tool::{Format, Profile};
use crate::preflight_usage::{judge, Reading};
pub use crate::preflight_usage_grok::{
    command_check, parse_screen_reset, parse_usage_json, parse_usage_json_in, usage_json_readings,
};
use crate::preflight_used_lines::UnknownAction;

/// One run reads at most this many times `max_bytes` of Codex session files.
const SCAN_BUDGET: u64 = 16;

/// A time stamp more than this far in the future is not believed (seconds).
const MAX_SKEW: i64 = 300;

/// A reset up to this long before its reading time is that minute (seconds).
pub(crate) const RESET_SLACK: i64 = 60;

/// The length of a weekly window in minutes.
const WEEK_MINUTES: i64 = 7 * 24 * 60;

/// The usage file of a profile, or `None` when no home folder is known.
/// `path` of the profile wins (`~/` is the home folder). Else: codex
/// `<CODEX_HOME or ~/.codex>/sessions`; else `<config folder>/usage.json`.
pub fn resolve_path(profile: &Profile, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let set = |name: &str| env(name).filter(|v| !v.is_empty());
    let home = || {
        set("HOME")
            .or_else(|| set("USERPROFILE"))
            .map(PathBuf::from)
    };
    if let Some(path) = &profile.path {
        return match path.strip_prefix("~/") {
            Some(rest) => Some(home()?.join(rest)),
            None => Some(PathBuf::from(path)),
        };
    }
    let (variable, folder) = profile.tool.config_folder();
    let config = match variable.and_then(set) {
        Some(dir) => PathBuf::from(dir),
        None => home()?.join(folder),
    };
    Some(match profile.format {
        Format::CodexSessions => config.join("sessions"),
        _ => config.join("usage.json"),
    })
}

/// The usage source of a file profile for a reason: a fixed word, never a path (#289).
pub fn file_source(format: Format) -> &'static str {
    match format {
        Format::CodexSessions => "session log",
        _ => "usage file",
    }
}

/// The usage check of a file profile; each failure is *usage unknown*.
pub fn file_check(profile: &Profile, now: Timestamp) -> (Check, Vec<Reading>) {
    let read = match profile.path.as_deref().map(Path::new) {
        None => Err("no home folder for the usage file".to_string()),
        Some(path) => match profile.format {
            Format::CodexSessions => codex_readings(path, profile, now),
            _ => usage_json_readings(path, profile, now),
        },
    };
    match read {
        Ok(readings) => (judge(&readings, profile, now), readings),
        Err(why) => (unknown(profile, &why), Vec::new()),
    }
}

/// The check of usage that coor cannot read: `unknown_action` decides.
pub(crate) fn unknown(profile: &Profile, why: &str) -> Check {
    let why = format!("usage unknown: {why}");
    let outcome = match profile.unknown_action {
        UnknownAction::Full => Outcome::Ready(Level::Full),
        UnknownAction::ReviewOnly => Outcome::Ready(Level::ReviewOnly),
        UnknownAction::Wait => Outcome::wait(&why, Some(profile.retry)),
    };
    Check {
        name: "usage".into(),
        outcome,
        detail: why,
    }
}

/// Refuse a reading time in the future or older than `max_age`.
pub(crate) fn check_age(
    at: Timestamp,
    profile: &Profile,
    now: Timestamp,
    what: &str,
) -> Result<(), String> {
    let age = now.as_second() - at.as_second();
    if age < -MAX_SKEW {
        return Err(format!("{what} time is in the future"));
    }
    if age > i64::try_from(profile.max_age).unwrap_or(i64::MAX) {
        return Err(format!(
            "{what} is older than max_age ({} s)",
            profile.max_age
        ));
    }
    Ok(())
}

/// A percent from 0 to 100; a number over 100 is a full limit (100).
pub(crate) fn used_percent(value: Option<&Value>) -> Option<f64> {
    let used = value?.as_f64()?;
    (used.is_finite() && used >= 0.0).then(|| used.min(100.0))
}

/// A reset after the reading time `at` that has passed started a new window:
/// 0 % with no reset. A reset over `RESET_SLACK` before `at` is usage unknown:
/// `used` was read after it, so one of them is wrong (review of PR #507).
pub(crate) fn rolled(
    what: &str,
    label: String,
    used: f64,
    (reset, at): (Timestamp, Timestamp),
    now: Timestamp,
) -> Result<Reading, String> {
    if reset.as_second() < at.as_second().saturating_sub(RESET_SLACK) {
        return Err(format!("{what} reset is before its reading time"));
    }
    Ok(if reset <= now {
        Reading {
            label,
            used: 0.0,
            reset: None,
        }
    } else {
        Reading {
            label,
            used,
            reset: Some(reset),
        }
    })
}

/// The modification time of a file.
fn modified(meta: &std::fs::Metadata) -> Option<Timestamp> {
    Timestamp::try_from(meta.modified().ok()?).ok()
}

/// The newest `*.jsonl` file under the Codex `sessions/<y>/<m>/<d>/` folder.
pub fn newest_session(sessions: &Path) -> Result<Option<PathBuf>, String> {
    Ok(session_files(sessions)?.into_iter().next())
}

/// The `*.jsonl` files of the two newest day folders that have one, the
/// newest change time first. A session that started yesterday can still
/// write, so yesterday's folder counts too.
pub fn session_files(sessions: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found: Vec<(Timestamp, PathBuf)> = Vec::new();
    let mut days = 0;
    for year in numbered(sessions)? {
        for month in numbered(&year)? {
            for day in numbered(&month)? {
                let before = found.len();
                let entries = std::fs::read_dir(&day)
                    .map_err(|e| format!("cannot read the session folder: {}", e.kind()))?;
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().is_some_and(|x| x == "jsonl") {
                        if let Some(at) = entry
                            .metadata()
                            .ok()
                            .filter(|m| m.is_file())
                            .as_ref()
                            .and_then(modified)
                        {
                            found.push((at, path));
                        }
                    }
                }
                days += usize::from(found.len() > before);
                if days >= 2 {
                    return Ok(newest_first(found));
                }
            }
        }
    }
    Ok(newest_first(found))
}

fn newest_first(mut found: Vec<(Timestamp, PathBuf)>) -> Vec<PathBuf> {
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|(_, p)| p).collect()
}

/// The sub-folders of `dir` whose name is a number, the highest first. A
/// missing folder has none.
fn numbered(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read the session folder: {}", e.kind())),
    };
    let mut out: Vec<(u32, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| Some((e.file_name().to_str()?.parse().ok()?, e.path())))
        .collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.0));
    Ok(out.into_iter().map(|(_, p)| p).collect())
}

/// Read the newest `rate_limits` of the Codex session files. The newest file
/// is read from its end, `max_bytes` at a time. A file with no `rate_limits`
/// line at all is a session with no finished turn (it stopped before its
/// first `token_count` event): then the next newest file counts. A file that
/// has a `rate_limits` line never falls back to an older one, also when that
/// line has a null `rate_limits` or a null `primary` (usage unknown). One run
/// reads at most `SCAN_BUDGET` times `max_bytes`.
pub fn codex_readings(
    sessions: &Path,
    profile: &Profile,
    now: Timestamp,
) -> Result<Vec<Reading>, String> {
    let files = session_files(sessions)?;
    if files.is_empty() {
        return Err("no codex session file".into());
    }
    let mut budget = profile.max_bytes.saturating_mul(SCAN_BUDGET);
    for path in &files {
        if let Some((line, limits, file_time)) = last_rate_limits_in(path, profile, &mut budget)? {
            return codex_line_readings(&line, &limits, file_time, profile, now);
        }
    }
    Err("no rate_limits in the codex session files".into())
}

/// The last line of a session file with a `rate_limits` key, read
/// from the end in parts of `max_bytes`. A line longer than `max_bytes` is
/// skipped (a tool output, not a `token_count` line). `None`: the whole file
/// has none. An empty `budget` before the start of the file is an error.
fn last_rate_limits_in(
    path: &Path,
    profile: &Profile,
    budget: &mut u64,
) -> Result<Option<(Value, Value, Option<Timestamp>)>, String> {
    let fail = |e: std::io::Error| format!("cannot read the session file: {}", e.kind());
    let mut file = File::open(path).map_err(fail)?;
    let meta = file.metadata().map_err(fail)?;
    let chunk = profile.max_bytes.max(1);
    let mut end = meta.len();
    // The start of the first line of the later part: the end of a line that
    // began in this part.
    let mut carry: Vec<u8> = Vec::new();
    while end > 0 {
        if *budget == 0 {
            return Err(format!(
                "no rate_limits in the last {} bytes of the codex session files",
                profile.max_bytes.saturating_mul(SCAN_BUDGET)
            ));
        }
        let size = chunk.min(end).min(*budget);
        let start = end - size;
        *budget -= size;
        file.seek(SeekFrom::Start(start)).map_err(fail)?;
        let mut bytes = Vec::new();
        file.by_ref()
            .take(size)
            .read_to_end(&mut bytes)
            .map_err(fail)?;
        bytes.append(&mut carry);
        let lines = if start == 0 {
            &bytes[..]
        } else {
            match bytes.iter().position(|b| *b == b'\n') {
                Some(nl) => {
                    let (head, rest) = bytes.split_at(nl + 1);
                    if head.len() as u64 <= chunk {
                        carry = head[..nl].to_vec();
                    }
                    rest
                }
                None => {
                    if bytes.len() as u64 <= chunk {
                        carry = bytes.clone();
                    }
                    &[][..]
                }
            }
        };
        if let Some((line, limits)) = last_rate_limits(&String::from_utf8_lossy(lines)) {
            return Ok(Some((line, limits, modified(&meta))));
        }
        end = start;
    }
    Ok(None)
}

/// The last line of `text` with a `rate_limits` key, whatever its value: a
/// null `rate_limits` or `primary` is the newest reading too, and it is usage
/// unknown (review of PR #507).
fn last_rate_limits(text: &str) -> Option<(Value, Value)> {
    text.lines()
        .rev()
        .filter(|line| line.contains("\"rate_limits\""))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|line| {
            let limits = find_rate_limits(&line, 0)?.clone();
            Some((line, limits))
        })
}

/// The readings of the last line with a `rate_limits` key.
/// `file_time` is the reading time when the line has no `timestamp`.
pub fn parse_codex_tail(
    text: &str,
    file_time: Option<Timestamp>,
    profile: &Profile,
    now: Timestamp,
) -> Result<Vec<Reading>, String> {
    let (line, limits) = last_rate_limits(text)
        .ok_or_else(|| "no rate_limits in the codex session file".to_string())?;
    codex_line_readings(&line, &limits, file_time, profile, now)
}

/// The readings of one `rate_limits` line, after the time checks.
fn codex_line_readings(
    line: &Value,
    limits: &Value,
    file_time: Option<Timestamp>,
    profile: &Profile,
    now: Timestamp,
) -> Result<Vec<Reading>, String> {
    let at = line
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(|t| t.parse::<Timestamp>().ok())
        .or(file_time)
        .ok_or_else(|| "codex rate_limits have no time".to_string())?;
    check_age(at, profile, now, "codex rate_limits")?;
    if !limits.is_object() {
        return Err("codex rate_limits are not an object".into());
    }
    let mut readings = Vec::new();
    for (key, required) in [("primary", true), ("secondary", false)] {
        match limits.get(key).filter(|w| !w.is_null()) {
            Some(window) => readings.push(codex_window(key, window, at, now)?),
            None if required => return Err(format!("codex rate_limits have no {key}")),
            None => {}
        }
    }
    Ok(readings)
}

/// The value of a `rate_limits` key (null too), at most 4 levels deep
/// (`payload.rate_limits` in the session files).
fn find_rate_limits(value: &Value, depth: u8) -> Option<&Value> {
    let object = value.as_object()?;
    if let Some(limits) = object.get("rate_limits") {
        return Some(limits);
    }
    if depth >= 4 {
        return None;
    }
    object.values().find_map(|v| find_rate_limits(v, depth + 1))
}

/// One Codex window: `used_percent`, `window_minutes` and `resets_at` (Unix
/// seconds or RFC 3339) or `resets_in_seconds` (from the line time).
fn codex_window(
    key: &str,
    window: &Value,
    at: Timestamp,
    now: Timestamp,
) -> Result<Reading, String> {
    let used = used_percent(window.get("used_percent"))
        .ok_or_else(|| format!("codex {key} has no used_percent"))?;
    let minutes = window.get("window_minutes").and_then(Value::as_i64);
    let label = match (minutes, key) {
        (Some(WEEK_MINUTES), _) | (None, "primary") => "Weekly limit".to_string(),
        (Some(300), _) => "Session limit".to_string(),
        (Some(n), _) => format!("{n}-minute limit"),
        (None, _) => "Secondary limit".to_string(),
    };
    let reset = match (window.get("resets_at"), window.get("resets_in_seconds")) {
        (Some(Value::Number(n)), _) => n.as_i64().and_then(|s| Timestamp::from_second(s).ok()),
        (Some(Value::String(t)), _) => t.parse::<Timestamp>().ok(),
        (_, Some(n)) => n
            .as_i64()
            .and_then(|s| Timestamp::from_second(at.as_second().checked_add(s)?).ok()),
        _ => None,
    }
    .ok_or_else(|| format!("codex {key} has no reset time"))?;
    rolled(&format!("codex {key}"), label, used, (reset, at), now)
}
