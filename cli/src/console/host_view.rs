//! The host snapshot of each agent in the terminal console (NeoTech/agent-swarm#370): the text of worker/src/web_console_hosts.ts from `hosts` and `host_history` of the /console snapshot; docs/protocol.md, section 29.
use super::view::safe;
use ratatui::{
    style::{Color, Style},
    text::Line,
};
use serde_json::Value;

/// The newest snapshot view of an agent in the `hosts` groups, when it has a valid shape.
fn view<'a>(data: &'a Value, id: &str) -> Option<&'a Value> {
    data["hosts"]
        .as_array()?
        .iter()
        .flat_map(|group| group["agents"].as_array().into_iter().flatten())
        .find(|view| {
            view["agent_id"] == id
                && view["host"].is_string()
                && view["cores"].is_u64()
                && view["stale"].is_boolean()
                && view["age_ms"].is_number()
        })
}

/// The age as the web console says it: `now`, `5 min ago`, `3 h ago`.
fn age(ms: f64) -> String {
    let minutes = (ms.max(0.0) / 60_000.0).floor() as u64;
    match minutes {
        0 => "now".into(),
        1..=119 => format!("{minutes} min ago"),
        _ => format!("{} h ago", minutes / 60),
    }
}

fn number(value: &Value, unit: &str) -> String {
    value
        .as_f64()
        .map_or_else(|| "-".into(), |n| format!("{n}{unit}"))
}

/// `build_limit`: a number, or one of its fixed words (#677). Anything else shows a dash.
fn build_limit(value: &Value) -> String {
    value
        .as_str()
        .filter(|word| crate::host::BUILD_LIMIT_WORDS.contains(word))
        .map_or_else(|| number(value, ""), str::to_owned)
}

/// The flags of a view. Only the fixed words count; anything else is dropped.
fn flags(view: &Value) -> Vec<&str> {
    const WORDS: [&str; 5] = [
        "stale",
        "overloaded",
        "low-memory",
        "low-disk",
        "usage-near-limit",
    ];
    view["flags"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|flag| WORDS.contains(flag))
        .collect()
}

/// The host text of an agent, for example
/// `host lab-1: load 0.5/8, mem 4096 MB, disk 90000 MB, builds 1/2, runner idle, usage claude 40%, capacity full, 3 min ago [overloaded]`.
/// A snapshot older than 15 minutes ends with `[stale]`. `None` when the agent sent no snapshot.
pub(super) fn text(data: &Value, id: &str) -> Option<String> {
    let view = view(data, id)?;
    let usage = crate::usage_windows::usage_summary(view);
    let word = |key: &str| view[key].as_str().unwrap_or("-").to_owned();
    let marks: String = flags(view)
        .iter()
        .map(|flag| format!(" [{flag}]"))
        .collect();
    Some(safe(&format!(
        "host {}: load {}/{}, mem {}, disk {}, builds {}/{}, runner {}, usage {usage}, capacity {}, {}{marks}",
        word("host"),
        number(&view["load_1m"], ""),
        view["cores"],
        number(&view["memory_free_mb"], " MB"),
        number(&view["disk_free_mb"], " MB"),
        number(&view["builds"], ""),
        build_limit(&view["build_limit"]),
        word("runner"),
        word("capacity"),
        age(view["age_ms"].as_f64().unwrap_or(0.0)),
    )))
}

/// The fleet line of the host text. A stale snapshot is dark grey, so it does not read as current;
/// another flag is yellow.
pub(super) fn line(data: &Value, id: &str) -> Option<Line<'static>> {
    let text = text(data, id)?;
    let view = view(data, id)?;
    let color = if view["stale"] == true {
        Color::DarkGray
    } else if flags(view).is_empty() {
        Color::Reset
    } else {
        Color::Yellow
    };
    Some(Line::styled(text, Style::default().fg(color)))
}

/// The detail line of the usage windows (#374): every window with its name, `na` and `-` apart.
pub(super) fn usage_windows(data: &Value, id: &str) -> Option<String> {
    let detail = crate::usage_windows::usage_detail(view(data, id)?)?;
    Some(safe(&format!("usage windows: {detail}")))
}

/// The short mark of a snapshot with a flag, for the compact entry, for example `host: overloaded`.
pub(super) fn warning(data: &Value, id: &str) -> Option<String> {
    let flags = flags(view(data, id)?);
    (!flags.is_empty()).then(|| format!("host: {}", flags.join(", ")))
}

/// One row of the history as block characters from zero to the high value. `None` without a value.
fn spark(points: &[Value], key: &str) -> Option<String> {
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let values: Vec<Option<f64>> = points.iter().map(|point| point[key].as_f64()).collect();
    values.iter().flatten().next()?;
    let high = values.iter().flatten().copied().fold(0.0_f64, f64::max);
    Some(
        values
            .iter()
            .map(|value| match value {
                None => '·',
                Some(_) if high <= 0.0 => BLOCKS[0],
                Some(v) => BLOCKS[((v / high) * 7.0).round().clamp(0.0, 7.0) as usize],
            })
            .collect(),
    )
}

/// The history line of the agent detail: the kept snapshots, oldest first, one block row each for
/// load, free memory and usage (up to 24 snapshots, from zero to the high value).
pub(super) fn history(data: &Value, id: &str) -> Option<String> {
    let points = data["host_history"][id]
        .as_array()
        .filter(|points| !points.is_empty())?;
    let rows: Vec<String> = [
        ("load_1m", "load"),
        ("memory_free_mb", "free memory"),
        ("usage_percent", "usage"),
    ]
    .iter()
    .filter_map(|(key, name)| spark(points, key).map(|row| format!("{name} {row}")))
    .collect();
    (!rows.is_empty()).then(|| format!("host history ({}): {}", points.len(), rows.join(", ")))
}

#[cfg(test)]
#[path = "host_view_tests.rs"]
mod tests;
