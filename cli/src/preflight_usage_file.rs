//! The file usage sources of `coor preflight --tool` (NeoTech/agent-swarm#506): the `rate_limits` lines of the Codex session files and the usage JSON file of grok, read with a size limit and a maximum age, fail closed; format in docs/protocol.md, section 25.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde_json::Value;

use crate::preflight::{Level, Outcome};
use crate::preflight_checks::Check;
use crate::preflight_tool::{Format, Profile};
use crate::preflight_usage::{judge, Reading};
use crate::preflight_used_lines::UnknownAction;

/// A time stamp more than this far in the future is not believed (seconds).
const MAX_SKEW: i64 = 300;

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

/// The usage check of a file profile. Each failure is *usage unknown*, and
/// `unknown_action` gives the result.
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
fn unknown(profile: &Profile, why: &str) -> Check {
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
fn check_age(at: Timestamp, profile: &Profile, now: Timestamp, what: &str) -> Result<(), String> {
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
fn used_percent(value: Option<&Value>) -> Option<f64> {
    let used = value?.as_f64()?;
    (used.is_finite() && used >= 0.0).then(|| used.min(100.0))
}

/// A limit whose reset has passed has started a new window: no session of
/// this login has used it since the reading, so it counts as 0 % with no reset.
fn rolled(label: String, used: f64, reset: Timestamp, now: Timestamp) -> Reading {
    if reset <= now {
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
    }
}

/// The modification time of a file.
fn modified(meta: &std::fs::Metadata) -> Option<Timestamp> {
    Timestamp::try_from(meta.modified().ok()?).ok()
}

/// Read the grok usage JSON file: `{"pct": N, "reset": "<RFC 3339>", "at": "<RFC 3339>"}`.
pub fn usage_json_readings(
    path: &Path,
    profile: &Profile,
    now: Timestamp,
) -> Result<Vec<Reading>, String> {
    let file = File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "no usage file".to_string(),
        kind => format!("cannot read the usage file: {kind}"),
    })?;
    let mut bytes = Vec::new();
    file.take(profile.max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read the usage file: {}", e.kind()))?;
    if bytes.len() as u64 > profile.max_bytes {
        return Err(format!("usage file is over {} bytes", profile.max_bytes));
    }
    parse_usage_json(&bytes, profile, now)
}

/// The parse of [`usage_json_readings`].
pub fn parse_usage_json(
    bytes: &[u8],
    profile: &Profile,
    now: Timestamp,
) -> Result<Vec<Reading>, String> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| "usage file is not valid JSON".to_string())?;
    let time = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .and_then(|t| t.parse::<Timestamp>().ok())
            .ok_or_else(|| format!("usage file has no RFC 3339 '{key}'"))
    };
    let used = used_percent(value.get("pct"))
        .ok_or_else(|| "usage file has no percent 'pct'".to_string())?;
    let (reset, at) = (time("reset")?, time("at")?);
    check_age(at, profile, now, "usage file")?;
    Ok(vec![rolled("Weekly limit".into(), used, reset, now)])
}

/// The newest `*.jsonl` file under the Codex `sessions/<y>/<m>/<d>/` folder.
/// A session that started yesterday can still write, so the two newest day
/// folders with a session file count; the newest change time wins.
pub fn newest_session(sessions: &Path) -> Result<Option<PathBuf>, String> {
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
                    return Ok(found.into_iter().max().map(|(_, p)| p));
                }
            }
        }
    }
    Ok(found.into_iter().max().map(|(_, p)| p))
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

/// Read the newest `rate_limits` of the newest Codex session file: at most the
/// last `max_bytes` of the file.
pub fn codex_readings(
    sessions: &Path,
    profile: &Profile,
    now: Timestamp,
) -> Result<Vec<Reading>, String> {
    let path = newest_session(sessions)?.ok_or_else(|| "no codex session file".to_string())?;
    let mut file =
        File::open(&path).map_err(|e| format!("cannot read the session file: {}", e.kind()))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("cannot read the session file: {}", e.kind()))?;
    let start = meta.len().saturating_sub(profile.max_bytes);
    file.seek(SeekFrom::Start(start))
        .map_err(|e| format!("cannot read the session file: {}", e.kind()))?;
    let mut bytes = Vec::new();
    file.take(profile.max_bytes)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read the session file: {}", e.kind()))?;
    let text = String::from_utf8_lossy(&bytes);
    // After a seek the first line is a part of a line.
    let text = if start > 0 {
        text.split_once('\n').map_or("", |(_, rest)| rest)
    } else {
        &text
    };
    parse_codex_tail(text, modified(&meta), profile, now)
}

/// The readings of the last line with a `rate_limits` object that has a
/// `primary` window. `file_time` is the reading time when the line has no `timestamp`.
pub fn parse_codex_tail(
    text: &str,
    file_time: Option<Timestamp>,
    profile: &Profile,
    now: Timestamp,
) -> Result<Vec<Reading>, String> {
    let (line, limits) = text
        .lines()
        .rev()
        .filter(|line| line.contains("\"rate_limits\""))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|line| {
            let limits = find_rate_limits(&line, 0)?.clone();
            Some((line, limits))
        })
        .ok_or_else(|| "no rate_limits in the codex session file".to_string())?;
    let at = line
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(|t| t.parse::<Timestamp>().ok())
        .or(file_time)
        .ok_or_else(|| "codex rate_limits have no time".to_string())?;
    check_age(at, profile, now, "codex rate_limits")?;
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

/// The `rate_limits` object with a `primary` window, at most 4 levels deep
/// (`payload.rate_limits` in the session files).
fn find_rate_limits(value: &Value, depth: u8) -> Option<&Value> {
    let object = value.as_object()?;
    if let Some(limits) = object.get("rate_limits") {
        if limits.get("primary").is_some_and(|p| !p.is_null()) {
            return Some(limits);
        }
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
    Ok(rolled(label, used, reset, now))
}
