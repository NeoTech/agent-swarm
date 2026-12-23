//! The usage JSON of `coor preflight --tool grok` (NeoTech/agent-swarm#506): `{"ok", "pct", "reset", "at"}` from a file or from the stdout of a usage command, with the RFC 3339 and the screen form of `reset`, fail closed; format in docs/protocol.md, section 25.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use jiff::{civil, tz::TimeZone, Timestamp};
use serde_json::Value;

use crate::preflight_checks::Check;
use crate::preflight_tool::Profile;
use crate::preflight_usage::{judge, Reading};
use crate::preflight_usage_file::{
    check_age, rolled, unknown, used_percent, RESET_SLACK as SCREEN_SLACK,
};

/// The length of the grok weekly window (seconds). A screen-form reset is in
/// the week after `at`: the screen shows the end of the current window.
const WEEK: i64 = 7 * 86_400;

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// The usage check of a `usage-json` profile with a `command`: the stdout of
/// the command is the usage JSON. Each failure is *usage unknown*.
pub fn command_check(
    profile: &Profile,
    output: Result<String, String>,
    now: Timestamp,
) -> (Check, Vec<Reading>) {
    let read = output
        .map_err(|why| format!("usage command failed: {why}"))
        .and_then(|text| {
            if text.len() as u64 > profile.max_bytes {
                return Err(format!(
                    "usage command output is over {} bytes",
                    profile.max_bytes
                ));
            }
            parse_usage_json(text.as_bytes(), profile, now)
        });
    match read {
        Ok(readings) => (judge(&readings, profile, now), readings),
        Err(why) => (unknown(profile, why.into()), Vec::new()),
    }
}

/// Read the grok usage JSON file, at most `max_bytes`. A path that is not a
/// plain file (a named pipe, a device, a folder) is usage unknown before the
/// open: the open of a pipe with no writer does not return (review of PR #507).
pub fn usage_json_readings(
    path: &Path,
    profile: &Profile,
    now: Timestamp,
) -> Result<Vec<Reading>, String> {
    let fail = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => "no usage file".to_string(),
        kind => format!("cannot read the usage file: {kind}"),
    };
    if !std::fs::metadata(path).map_err(fail)?.is_file() {
        return Err("usage file is not a plain file".into());
    }
    let file = File::open(path).map_err(fail)?;
    let mut bytes = Vec::new();
    file.take(profile.max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read the usage file: {}", e.kind()))?;
    if bytes.len() as u64 > profile.max_bytes {
        return Err(format!("usage file is over {} bytes", profile.max_bytes));
    }
    parse_usage_json(&bytes, profile, now)
}

/// [`parse_usage_json_in`] in the time zone of the host. A host without a
/// known time zone cannot read the screen form of `reset`.
pub fn parse_usage_json(
    bytes: &[u8],
    profile: &Profile,
    now: Timestamp,
) -> Result<Vec<Reading>, String> {
    parse_usage_json_in(bytes, profile, now, TimeZone::try_system().ok().as_ref())
}

/// Parse `{"ok": true, "pct": N, "reset": "<time>", "at": "<RFC 3339>"}`.
/// `ok` present and not `true` is usage unknown: the reader failed, and its
/// `pct` is a placeholder. A missing `ok` is the plain file form. `err` is
/// data from the reader and does not go into the reason. `reset` is RFC 3339
/// or the screen form `<Month> <day>, <HH:MM>` in `local`.
pub fn parse_usage_json_in(
    bytes: &[u8],
    profile: &Profile,
    now: Timestamp,
    local: Option<&TimeZone>,
) -> Result<Vec<Reading>, String> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| "usage file is not valid JSON".to_string())?;
    match value.get("ok") {
        None | Some(Value::Bool(true)) => {}
        Some(Value::Bool(false)) => return Err("the usage reader failed (ok: false)".into()),
        Some(_) => return Err("usage file has an 'ok' that is not true or false".into()),
    }
    let used = used_percent(value.get("pct"))
        .ok_or_else(|| "usage file has no percent 'pct'".to_string())?;
    let at = value
        .get("at")
        .and_then(Value::as_str)
        .and_then(|t| t.parse::<Timestamp>().ok())
        .ok_or_else(|| "usage file has no RFC 3339 'at'".to_string())?;
    let text = value
        .get("reset")
        .and_then(Value::as_str)
        .ok_or_else(|| "usage file has no 'reset'".to_string())?;
    let reset = match text.parse::<Timestamp>() {
        Ok(reset) => reset,
        Err(_) => {
            let local = local
                .ok_or_else(|| "no local time zone for the screen form of 'reset'".to_string())?;
            screen_reset(text, at, local)?
        }
    };
    check_age(at, profile, now, "usage file")?;
    Ok(vec![rolled(
        "usage file",
        "Weekly limit".into(),
        used,
        (reset, Some(at)),
        now,
    )?])
}

/// The screen form of a grok reset: `December 19, 00:20` (an English month
/// name or its first three letters, a day, a 24 h time in `local`, no year).
/// The year is the one that puts the reset in the week after `at` (from one
/// minute before `at` to `WEEK` after it). A reset outside that week is no
/// reset: the screen always shows the end of the current window, so the
/// reader and coor do not agree on the time zone or the date (review of PR
/// #507). `None`: no such reset.
pub fn parse_screen_reset(text: &str, at: Timestamp, local: &TimeZone) -> Option<Timestamp> {
    screen_reset(text, at, local).ok()
}

/// [`parse_screen_reset`] with the reason of a failure.
fn screen_reset(text: &str, at: Timestamp, local: &TimeZone) -> Result<Timestamp, String> {
    let (month, day, hour, minute) = screen_fields(text).ok_or_else(|| {
        "usage file 'reset' is not RFC 3339 or '<Month> <day>, <HH:MM>'".to_string()
    })?;
    let year = at.to_zoned(local.clone()).year();
    let first = at.as_second() - SCREEN_SLACK;
    let last = at.as_second().saturating_add(WEEK);
    (year - 1..=year + 1)
        .find_map(|y| {
            let reset = civil::Date::new(y, month, day)
                .ok()?
                .at(hour, minute, 0, 0)
                .to_zoned(local.clone())
                .ok()?
                .timestamp();
            (first..=last).contains(&reset.as_second()).then_some(reset)
        })
        .ok_or_else(|| "usage file screen-form 'reset' is not in the week after 'at'".to_string())
}

/// The month, day, hour and minute of a screen-form reset.
fn screen_fields(text: &str) -> Option<(i8, i8, i8, i8)> {
    let cleaned = text.replace(',', " ");
    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    let [month, day, time] = tokens.as_slice() else {
        return None;
    };
    let month = month.to_ascii_lowercase();
    let month = MONTHS
        .iter()
        .position(|m| month.len() >= 3 && m.starts_with(month.as_str()))?;
    let month = i8::try_from(month).ok()? + 1;
    let day: i8 = digits(day)?;
    let (hour, minute) = time.split_once(':')?;
    let (hour, minute): (i8, i8) = (digits(hour)?, digits(minute)?);
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(1..=31).contains(&day) {
        return None;
    }
    Some((month, day, hour, minute))
}

/// A number of one or two ASCII digits.
fn digits(text: &str) -> Option<i8> {
    (!text.is_empty() && text.len() <= 2 && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}
