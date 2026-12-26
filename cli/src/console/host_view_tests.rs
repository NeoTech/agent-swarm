//! Pins for NeoTech/agent-swarm#370: the terminal console shows the host snapshots, with a stale mark in text.
use super::*;
use crate::console::{layout_tests::agent_detail, model::Model};
use serde_json::json;

const NOW: i64 = 1_798_848_000_000; // 2027-01-02T00:00:00Z

fn view(id: &str, age_ms: u64, flags: &[&str]) -> Value {
    json!({
        "agent_id": id, "host": "lab-1", "cores": 8, "load_1m": 0.5, "memory_free_mb": 4096,
        "disk_free_mb": 90000, "builds": 1, "build_limit": 2, "runner": "idle",
        "usage": {"tool": "claude", "percent": 40, "resets_at": null, "measured_at": null},
        "capacity": "full", "age_ms": age_ms, "stale": flags.contains(&"stale"), "flags": flags,
    })
}

fn data(views: &[Value]) -> Value {
    json!({"hosts": [{"host": "lab-1", "agents": views}]})
}

#[test]
fn a_fresh_snapshot_shows_label_load_memory_usage_and_age() {
    let text = text(&data(&[view("one", 180_000, &[])]), "one").unwrap();
    assert_eq!(
        text,
        "host lab-1: load 0.5/8, mem 4096 MB, disk 90000 MB, builds 1/2, runner idle, usage claude 40%, capacity full, 3 min ago"
    );
    assert!(!text.contains("stale"));
    assert_eq!(
        line(&data(&[view("one", 0, &[])]), "one").unwrap().style.fg,
        Some(Color::Reset)
    );
}

/// Issue #677: `off` and `load` show as words; a different word is dropped.
#[test]
fn a_build_limit_word_shows_as_the_limit() {
    for (limit, shown) in [
        ("off", "builds 1/off,"),
        ("load", "builds 1/load,"),
        ("free text", "builds 1/-,"),
    ] {
        let mut view = view("one", 0, &[]);
        view["build_limit"] = json!(limit);
        let text = text(&data(&[view]), "one").unwrap();
        assert!(text.contains(shown), "{text}");
    }
}

#[test]
fn a_stale_snapshot_has_the_stale_mark_in_text_and_grey() {
    let stale = data(&[view("one", 42 * 60_000, &["stale"])]);
    let text = text(&stale, "one").unwrap();
    assert!(text.ends_with("42 min ago [stale]"), "{text}");
    assert_eq!(line(&stale, "one").unwrap().style.fg, Some(Color::DarkGray));
    assert_eq!(warning(&stale, "one").as_deref(), Some("host: stale"));
}

#[test]
fn each_flag_shows_as_a_fixed_word_and_an_unknown_word_is_dropped() {
    let flags = [
        "overloaded",
        "low-memory",
        "free text /home/me",
        "usage-near-limit",
    ];
    let flagged = data(&[view("one", 0, &flags)]);
    let text = text(&flagged, "one").unwrap();
    assert!(
        text.ends_with("now [overloaded] [low-memory] [usage-near-limit]"),
        "{text}"
    );
    assert!(!text.contains("/home"));
    assert_eq!(line(&flagged, "one").unwrap().style.fg, Some(Color::Yellow));
    assert_eq!(
        warning(&flagged, "one").as_deref(),
        Some("host: overloaded, low-memory, usage-near-limit")
    );
}

#[test]
fn null_values_show_a_dash_and_a_missing_or_bad_view_shows_nothing() {
    let mut bare = view("one", 0, &[]);
    for key in [
        "load_1m",
        "memory_free_mb",
        "disk_free_mb",
        "builds",
        "build_limit",
        "runner",
        "usage",
        "capacity",
    ] {
        bare[key] = Value::Null;
    }
    let text = text(&data(&[bare]), "one").unwrap();
    assert_eq!(
        text,
        "host lab-1: load -/8, mem -, disk -, builds -/-, runner -, usage -, capacity -, now"
    );
    let all = data(&[view("one", 0, &[])]);
    assert_eq!(text_of(&all, "two"), None, "agent without a snapshot");
    assert_eq!(text_of(&json!({}), "one"), None, "old broker without hosts");
    assert_eq!(text_of(&json!({"hosts": "x"}), "one"), None);
    let mut broken = view("one", 0, &[]);
    broken["stale"] = json!("no");
    assert_eq!(text_of(&data(&[broken]), "one"), None, "invalid view");
    assert_eq!(warning(&all, "one"), None);
}

fn text_of(data: &Value, id: &str) -> Option<String> {
    text(data, id)
}

#[test]
fn terminal_control_characters_in_a_label_are_cleaned() {
    let mut view = view("one", 0, &[]);
    view["host"] = json!("x\u{1b}[2Jy");
    assert!(text(&data(&[view]), "one")
        .unwrap()
        .starts_with("host x[2Jy:"));
}

#[test]
fn the_history_line_draws_each_value_oldest_first() {
    let data = json!({"host_history": {"one": [
        {"at": "a", "load_1m": 0.0, "memory_free_mb": 8000, "usage_percent": null},
        {"at": "b", "load_1m": 4.0, "memory_free_mb": null, "usage_percent": null},
        {"at": "c", "load_1m": 8.0, "memory_free_mb": 4000, "usage_percent": null},
    ]}});
    assert_eq!(
        history(&data, "one").as_deref(),
        Some("host history (3): load ▁▅█, free memory █·▅")
    );
    assert_eq!(history(&data, "two"), None);
    assert_eq!(history(&json!({"host_history": {"one": []}}), "one"), None);
    assert_eq!(history(&json!({}), "one"), None);
}

fn model() -> Model {
    let mut model = Model::new("example/repo");
    let agent = |id: &str| json!({"agent_id": id, "role": "worker", "last_seen": "2027-01-01T23:59:00Z", "streams": 1, "unread": 0});
    model
        .snapshot(json!({
            "broker_time": NOW, "last_seq": 0, "messages": [], "leases": [],
            "agents": [agent("one"), agent("two")],
            "hosts": [{"host": "lab-1", "agents": [view("one", 42 * 60_000, &["stale"])]}],
            "host_history": {"one": [
                {"at": "a", "load_1m": 1.0, "memory_free_mb": 4000, "usage_percent": 10},
                {"at": "b", "load_1m": 2.0, "memory_free_mb": 2000, "usage_percent": 20}
            ]}
        }))
        .unwrap();
    model
}

#[test]
fn the_agent_detail_shows_the_host_text_with_the_stale_mark_and_the_history() {
    let mut model = model();
    let detail = agent_detail(&mut model);
    let rows: Vec<&str> = detail.lines().collect();
    // The line wraps at 90 columns: read the rows as one text.
    let flat = rows
        .iter()
        .map(|row| row.trim_matches(|c: char| c == '┃' || c == ' '))
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        flat.contains("host lab-1: load 0.5/8, mem 4096 MB"),
        "{detail}"
    );
    assert!(
        flat.contains("capacity full, 42 min ago [stale]"),
        "{detail}"
    );
    assert!(detail.contains("host history (2): load ▅█"), "{detail}");
    assert_eq!(
        rows.iter()
            .filter(|row| row.contains("host lab-1:"))
            .count(),
        1
    );
}

#[test]
fn an_agent_without_a_snapshot_has_no_host_line() {
    let mut model = model();
    model.selected = 1;
    let detail = agent_detail(&mut model);
    assert!(detail.contains("two (worker)"), "{detail}");
    assert!(!detail.contains("host lab-1:"), "{detail}");
    assert!(!detail.contains("host history"), "{detail}");
}

#[test]
fn the_fleet_filter_finds_a_stale_host_and_its_label() {
    let model = model();
    let texts = model.fleet_texts(&model.agents()[0].clone());
    let all = texts.join("\n");
    assert!(
        all.contains("host lab-1:") && all.contains("[stale]"),
        "{all}"
    );
}

fn window(name: &str, model: Option<&str>, percent: Option<u32>) -> Value {
    json!({"window": name, "model": model, "percent": percent, "resets_at": null,
        "measured_at": "2027-01-01T23:59:00Z"})
}

/// Issue #374: the host line shows the highest window and its name; the detail shows each window,
/// with `na` (not in the profile) apart from `-` (no reading) and `local` (no window at all).
#[test]
fn the_host_line_shows_the_highest_window_and_the_detail_shows_each_window() {
    let mut claude = view("one", 0, &[]);
    claude["windows"] = json!([
        window("session_5h", None, Some(43)),
        window("week", None, Some(99)),
        window("week_model", Some("fable"), Some(34)),
    ]);
    let shown = data(&[claude]);
    assert!(text(&shown, "one")
        .unwrap()
        .contains("usage wk 99%, capacity"));
    assert_eq!(
        usage_windows(&shown, "one").as_deref(),
        Some("usage windows: 5h 43%, wk 99%, wk fable 34%")
    );

    let mut codex = view("two", 0, &[]);
    codex["usage"] = Value::Null;
    codex["windows"] = json!([window("week", None, None)]);
    let shown = data(&[codex]);
    assert!(text(&shown, "two").unwrap().contains("usage -, capacity"));
    assert_eq!(
        usage_windows(&shown, "two").as_deref(),
        Some("usage windows: 5h na, wk -, wk model na")
    );

    let mut local = view("three", 0, &[]);
    local["usage"] = Value::Null;
    local["windows"] = json!([]);
    let shown = data(&[local]);
    assert!(text(&shown, "three")
        .unwrap()
        .contains("usage local, capacity"));

    // No reading at all (`windows` missing): `usage -` and no detail line.
    let mut none = view("four", 0, &[]);
    none["usage"] = Value::Null;
    let shown = data(&[none]);
    assert!(text(&shown, "four").unwrap().contains("usage -, capacity"));
    assert_eq!(usage_windows(&shown, "four"), None);
}
