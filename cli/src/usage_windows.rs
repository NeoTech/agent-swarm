//! The usage windows of a sub in the host snapshot (NeoTech/agent-swarm#374): which windows a tool has, the windows of one preflight reading, the check before they leave the host and their text for a person; wire format in docs/protocol.md, section 29.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::host::seconds;
use crate::preflight_tool::Tool;
use crate::preflight_usage::Reading;

/// The most windows in one snapshot: three names, and a few model families for `week_model`.
pub const MAX_WINDOWS: usize = 6;

/// The fixed set of window names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowName {
    /// The 5-hour window (the session).
    Session5h,
    /// The weekly window of all models.
    Week,
    /// The weekly window of one model family.
    WeekModel,
}

impl WindowName {
    pub const ALL: [WindowName; 3] = [Self::Session5h, Self::Week, Self::WeekModel];

    /// The word on the wire.
    pub fn word(self) -> &'static str {
        match self {
            Self::Session5h => "session_5h",
            Self::Week => "week",
            Self::WeekModel => "week_model",
        }
    }

    pub fn parse(text: &str) -> Option<WindowName> {
        Self::ALL.into_iter().find(|name| name.word() == text)
    }

    /// The short name for a person: `5h`, `wk`, `wk <model>`.
    fn short(self) -> &'static str {
        match self {
            Self::Session5h => "5h",
            Self::Week | Self::WeekModel => "wk",
        }
    }
}

/// The windows that a tool has (its usage profile). A window that is not here is not applicable
/// (`na`); a window that is here and has no reading shows `-`. A local model has no tool and no window.
pub fn profile_windows(tool: Tool) -> &'static [WindowName] {
    match tool {
        Tool::Claude => &[
            WindowName::Session5h,
            WindowName::Week,
            WindowName::WeekModel,
        ],
        Tool::Agy => &[WindowName::Session5h, WindowName::Week],
        Tool::Codex | Tool::Grok => &[WindowName::Week],
    }
}

/// One window as the usage record keeps it. `percent` is `None` for a window without a reading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowRecord {
    pub window: String,
    /// The model family, for `week_model` only.
    #[serde(default)]
    pub model: Option<String>,
    pub percent: Option<f64>,
    pub resets_at: Option<String>,
    pub measured_at: String,
}

/// A model family as the broker accepts it: lower-case letters, digits, `.`, `_`, `-`; 1 to 32.
fn model_word(text: &str) -> Option<String> {
    let word = text.trim().to_ascii_lowercase();
    let mut chars = word.chars();
    let first = chars.next()?;
    (word.len() <= 32
        && (first.is_ascii_lowercase() || first.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c)))
    .then_some(word)
}

/// The window of one reading label, with the model family of a `week_model` window.
/// `Current session`, `Current week (all models)`, `Current week (<model>)` (claude, codex, grok), the
/// short forms `Session`, `Week`, `Weekly` and `Weekly limit` (#435), and `<pool> Five Hour Limit Remaining`, `<pool> Weekly Limit Remaining` (agy).
fn classify(tool: Tool, label: &str) -> Option<(WindowName, Option<String>)> {
    let lower = label.trim().to_ascii_lowercase();
    if tool == Tool::Agy {
        return if lower.ends_with("five hour limit remaining") {
            Some((WindowName::Session5h, None))
        } else if lower.ends_with("weekly limit remaining") {
            Some((WindowName::Week, None))
        } else {
            None
        };
    }
    let (name, inner) = match lower.split_once('(') {
        Some((name, inner)) => (name.trim_end(), Some(inner.strip_suffix(')')?)),
        None => (lower.as_str(), None),
    };
    if matches!(name, "current session" | "session" | "session limit") {
        return Some((WindowName::Session5h, None));
    }
    if !matches!(name, "current week" | "week" | "weekly" | "weekly limit") {
        return None;
    }
    let Some(inner) = inner.filter(|inner| *inner != "all models") else {
        return Some((WindowName::Week, None));
    };
    // `Current week (Sonnet only)`: the family is the word before ` only`.
    let inner = inner.strip_suffix(" only").unwrap_or(inner);
    Some((WindowName::WeekModel, Some(model_word(inner)?)))
}

fn record(
    name: WindowName,
    model: Option<String>,
    reading: Option<&Reading>,
    now: Timestamp,
) -> WindowRecord {
    WindowRecord {
        window: name.word().into(),
        model,
        percent: reading.map(|r| (r.used * 10.0).round() / 10.0),
        resets_at: reading.and_then(|r| r.reset).map(seconds),
        measured_at: seconds(now),
    }
}

/// The highest used percent of the agent's own tool and the reset of that limit. It comes only
/// from the usage command of the tool that preflight resolved (#358), never from a second tool.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageNote {
    pub tool: Tool,
    /// The highest used percent. `None` when the usage command was not run (#374).
    pub used: Option<f64>,
    pub reset: Option<Timestamp>,
    /// Each window of the tool profile, with its reading or none (#374).
    pub windows: Vec<WindowRecord>,
}

/// The worst reading: the highest used percent; on a tie, the latest reset.
pub fn worst_reading(readings: &[Reading]) -> Option<&Reading> {
    highest(readings.iter())
}

/// The highest used percent; on a tie, the latest reset.
fn highest<'a>(readings: impl Iterator<Item = &'a Reading>) -> Option<&'a Reading> {
    readings.max_by(|a, b| a.used.total_cmp(&b.used).then(a.reset.cmp(&b.reset)))
}

/// The windows of one preflight: one entry for each window of the tool profile. A window without a
/// reading has `percent: None`. A reading that fits no window of the profile is not a window.
pub fn windows_of(tool: Tool, readings: &[Reading], now: Timestamp) -> Vec<WindowRecord> {
    let sorted: Vec<(WindowName, Option<String>, &Reading)> = readings
        .iter()
        .filter(|r| r.used.is_finite())
        .filter_map(|r| classify(tool, &r.label).map(|(name, model)| (name, model, r)))
        .collect();
    let mut out = Vec::new();
    for name in profile_windows(tool) {
        if *name == WindowName::WeekModel {
            let mut models: Vec<&String> = sorted
                .iter()
                .filter(|(n, _, _)| n == name)
                .filter_map(|(_, m, _)| m.as_ref())
                .collect();
            models.sort();
            models.dedup();
            for model in &models {
                let best = highest(
                    sorted
                        .iter()
                        .filter(|(n, m, _)| n == name && m.as_ref() == Some(*model))
                        .map(|(_, _, r)| *r),
                );
                out.push(record(*name, Some((*model).clone()), best, now));
            }
            if models.is_empty() {
                out.push(record(*name, None, None, now));
            }
        } else {
            let best = highest(
                sorted
                    .iter()
                    .filter(|(n, _, _)| n == name)
                    .map(|(_, _, r)| *r),
            );
            out.push(record(*name, None, best, now));
        }
    }
    out.truncate(MAX_WINDOWS);
    out
}

/// The windows of a tool that was not read (a skipped usage command): each one has no reading.
pub fn unread_windows(tool: Tool, now: Timestamp) -> Vec<WindowRecord> {
    windows_of(tool, &[], now)
}

fn time_ok(text: &str) -> Option<String> {
    text.parse::<Timestamp>().ok().map(seconds)
}

/// The windows of a record as snapshot values. The record is a local file: each window is checked
/// again and a damaged window is dropped alone, so the snapshot is not refused for it.
pub fn snapshot_windows(records: &[WindowRecord]) -> Vec<Value> {
    let mut seen: Vec<(String, Option<String>)> = Vec::new();
    let mut out = Vec::new();
    for window in records {
        let valid = (|| {
            let name = WindowName::parse(&window.window)?;
            let model = match (name, window.model.as_deref()) {
                (WindowName::WeekModel, Some(m)) => Some(model_word(m).filter(|w| w == m)?),
                (WindowName::WeekModel, None) if window.percent.is_none() => None,
                (WindowName::WeekModel, None) => return None,
                (_, None) => None,
                (_, Some(_)) => return None,
            };
            let percent = match window.percent {
                Some(p) if p.is_finite() && (0.0..=100.0).contains(&p) => Some(p),
                Some(_) => return None,
                None => None,
            };
            let resets_at = match (&window.resets_at, percent) {
                (Some(text), Some(_)) => Some(time_ok(text)?),
                _ => None,
            };
            let key = (window.window.clone(), model.clone());
            if seen.contains(&key) {
                return None;
            }
            seen.push(key);
            Some(
                json!({"window": name.word(), "model": model, "percent": percent,
                "resets_at": resets_at, "measured_at": time_ok(&window.measured_at)?}),
            )
        })();
        if let Some(value) = valid {
            out.push(value);
        }
    }
    out.truncate(MAX_WINDOWS);
    out
}

fn label(window: &Value) -> String {
    let name = window["window"].as_str().and_then(WindowName::parse);
    match (name, window["model"].as_str()) {
        (Some(name), Some(model)) => format!("{} {model}", name.short()),
        (Some(WindowName::WeekModel), None) => "wk model".into(),
        (Some(name), None) => name.short().into(),
        (None, _) => "?".into(),
    }
}

fn percent(value: &Value) -> Option<f64> {
    value.as_f64().filter(|p| (0.0..=100.0).contains(p))
}

/// The usage of a snapshot view for the fleet line: the highest window and its name (`wk 99%`),
/// `local` for a host with no window, `-` without a reading. An older broker sends no `windows`: the
/// single `usage` value then gives `claude 40%`.
pub fn usage_summary(view: &Value) -> String {
    let windows = view["windows"].as_array();
    if windows.is_some_and(|list| list.is_empty()) {
        return "local".into();
    }
    let top = windows
        .into_iter()
        .flatten()
        .filter_map(|w| Some((percent(&w["percent"])?, w)))
        .max_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((value, window)) = top {
        return format!("{} {value}%", label(window));
    }
    match (
        view["usage"]["tool"].as_str(),
        percent(&view["usage"]["percent"]),
    ) {
        (Some(tool), Some(value)) => format!("{tool} {value}%"),
        _ => "-".into(),
    }
}

/// Every window for a detail view: `5h na, wk 99%, wk fable 34%`. A window that the profile does not
/// have is `na`; a window with no reading is `-`. `None` when the view has no window list.
pub fn usage_detail(view: &Value) -> Option<String> {
    let windows = view["windows"].as_array()?;
    if windows.is_empty() {
        return Some("local".into());
    }
    let mut parts = Vec::new();
    for name in WindowName::ALL {
        let of: Vec<&Value> = windows
            .iter()
            .filter(|w| w["window"] == name.word())
            .collect();
        if of.is_empty() {
            let word = if name == WindowName::WeekModel {
                "wk model"
            } else {
                name.short()
            };
            parts.push(format!("{word} na"));
        }
        for window in of {
            let shown =
                percent(&window["percent"]).map_or_else(|| "-".to_owned(), |v| format!("{v}%"));
            parts.push(format!("{} {shown}", label(window)));
        }
    }
    Some(parts.join(", "))
}
