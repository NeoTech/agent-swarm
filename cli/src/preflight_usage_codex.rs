//! The `rate_limits` line parser of the Codex session files for `coor preflight --tool codex` (NeoTech/agent-swarm#506): reading time, windows and reset rules; format in docs/protocol.md, section 25.

use jiff::Timestamp;
use serde_json::Value;

use crate::preflight_tool::Profile;
use crate::preflight_usage::Reading;
use crate::preflight_usage_file::{check_age, rolled, used_percent};

/// The length of a weekly window in minutes.
const WEEK_MINUTES: i64 = 7 * 24 * 60;

/// The last line of `text` with a `rate_limits` key, whatever its value: a
/// null `rate_limits` or `primary` is the newest reading too, and it is usage
/// unknown (review of PR #507).
pub(crate) fn last_rate_limits(text: &str) -> Option<(Value, Value)> {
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
///
/// The file change time of a line with no `timestamp` is only the latest
/// time the line can have: the line can be older. So a reset before it does
/// not prove that the reading is after the reset, and the reset-before-reading
/// rule of a `resets_at` applies only to the line `timestamp` (fourth review
/// of PR #507).
pub(crate) fn codex_line_readings(
    line: &Value,
    limits: &Value,
    file_time: Option<Timestamp>,
    profile: &Profile,
    now: Timestamp,
) -> Result<Vec<Reading>, String> {
    let stamp = line
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(|t| t.parse::<Timestamp>().ok());
    let at = stamp
        .or(file_time)
        .ok_or_else(|| "codex rate_limits have no time".to_string())?;
    check_age(at, profile, now, "codex rate_limits")?;
    if !limits.is_object() {
        return Err("codex rate_limits are not an object".into());
    }
    let mut readings = Vec::new();
    for (key, required) in [("primary", true), ("secondary", false)] {
        match limits.get(key).filter(|w| !w.is_null()) {
            Some(window) => readings.push(codex_window(key, window, (at, stamp), now)?),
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
/// seconds or RFC 3339) or `resets_in_seconds` (from the reading time). `at`
/// is the reading time; `stamp` the line `timestamp`, when the line has one.
fn codex_window(
    key: &str,
    window: &Value,
    (at, stamp): (Timestamp, Option<Timestamp>),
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
    // `resets_in_seconds` counts from the reading time, so a negative one is
    // before it whatever the source of that time: it is checked against `at`.
    let (reset, since) = match (window.get("resets_at"), window.get("resets_in_seconds")) {
        (Some(Value::Number(n)), _) => (
            n.as_i64().and_then(|s| Timestamp::from_second(s).ok()),
            stamp,
        ),
        (Some(Value::String(t)), _) => (t.parse::<Timestamp>().ok(), stamp),
        (_, Some(n)) => (
            n.as_i64()
                .and_then(|s| Timestamp::from_second(at.as_second().checked_add(s)?).ok()),
            Some(at),
        ),
        _ => (None, None),
    };
    let reset = reset.ok_or_else(|| format!("codex {key} has no reset time"))?;
    rolled(&format!("codex {key}"), label, used, (reset, since), now)
}
