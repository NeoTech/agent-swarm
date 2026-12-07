//! Tests of the usage windows of NeoTech/agent-swarm#374: the window names, `na` against `-`, `local`, a damaged window and the text.

use crate::host::{usage_record, Inputs, UsageNote, UsageRecord};
use crate::preflight::Outcome;
use crate::preflight_tool::Tool;
use crate::preflight_usage::Reading;
use crate::usage_windows::*;
use jiff::Timestamp;
use serde_json::json;

fn now() -> Timestamp {
    "2026-12-06T20:00:00Z".parse().unwrap()
}

fn reading(label: &str, used: f64) -> Reading {
    Reading {
        label: label.into(),
        used,
        reset: Some("2026-12-08T00:00:00Z".parse().unwrap()),
    }
}

fn claude_readings() -> Vec<Reading> {
    vec![
        reading("Current session", 43.0),
        reading("Current week (all models)", 99.0),
        reading("Current week (Fable)", 34.0),
    ]
}

fn inputs(usage: Option<UsageRecord>) -> Inputs {
    Inputs {
        label: "lab-7".into(),
        host: crate::preflight_checks::Host {
            disk_bytes: None,
            load: None,
            cpus: 1,
            memory_mb: None,
            swap_percent: None,
        },
        processes: None,
        config: Default::default(),
        usage,
        now: now(),
        reply_to: None,
    }
}

fn record_of(tool: Tool, readings: &[Reading]) -> UsageRecord {
    let note = UsageNote {
        tool,
        used: readings.iter().map(|r| r.used).reduce(f64::max),
        reset: None,
        windows: windows_of(tool, readings, now()),
    };
    usage_record(
        &Outcome::Ready(crate::preflight::Level::Full),
        Some(&note),
        now(),
    )
}

fn make(window: &str, model: Option<&str>, percent: f64) -> WindowRecord {
    WindowRecord {
        window: window.into(),
        model: model.map(str::to_owned),
        percent: Some(percent),
        resets_at: None,
        measured_at: "2026-12-06T20:00:00Z".into(),
    }
}

#[test]
fn each_window_name_is_a_fixed_word() {
    let words: Vec<&str> = WindowName::ALL.iter().map(|n| n.word()).collect();
    assert_eq!(words, ["session_5h", "week", "week_model"]);
    for name in WindowName::ALL {
        assert_eq!(WindowName::parse(name.word()), Some(name));
    }
    assert_eq!(WindowName::parse("month"), None);
}

#[test]
fn a_claude_like_profile_gives_three_windows() {
    let windows = snapshot_windows(&windows_of(Tool::Claude, &claude_readings(), now()));
    assert_eq!(windows.len(), 3);
    assert_eq!(windows[0]["window"], "session_5h");
    assert_eq!(windows[0]["percent"], 43.0);
    assert_eq!(windows[1]["window"], "week");
    assert_eq!(windows[1]["percent"], 99.0);
    assert_eq!(windows[2]["window"], "week_model");
    assert_eq!(windows[2]["model"], "fable");
    assert_eq!(windows[2]["resets_at"], "2026-12-08T00:00:00Z");
    let view = json!({"windows": windows});
    assert_eq!(usage_summary(&view), "wk 99%");
    assert_eq!(usage_detail(&view).unwrap(), "5h 43%, wk 99%, wk fable 34%");
}

#[test]
fn na_is_apart_from_no_reading_for_a_codex_like_profile() {
    // Codex has a week only: the other two names are absent from the list (`na`).
    assert_eq!(profile_windows(Tool::Codex), [WindowName::Week]);
    let unread = snapshot_windows(&unread_windows(Tool::Codex, now()));
    assert_eq!(unread.len(), 1);
    assert_eq!(unread[0]["window"], "week");
    assert!(unread[0]["percent"].is_null());
    let view = json!({"windows": unread, "usage": null});
    assert_eq!(usage_detail(&view).unwrap(), "5h na, wk -, wk model na");
    assert_eq!(usage_summary(&view), "-");
    // With a reading the week shows a number and the others stay `na`.
    let read = snapshot_windows(&windows_of(
        Tool::Codex,
        &[reading("Current week (all models)", 100.0)],
        now(),
    ));
    let view = json!({"windows": read});
    assert_eq!(usage_detail(&view).unwrap(), "5h na, wk 100%, wk model na");
    assert_eq!(usage_summary(&view), "wk 100%");
}

#[test]
fn a_claude_like_profile_without_reading_shows_a_dash_for_each_window() {
    let unread = snapshot_windows(&unread_windows(Tool::Claude, now()));
    assert_eq!(unread.len(), 3);
    let view = json!({"windows": unread});
    assert_eq!(usage_detail(&view).unwrap(), "5h -, wk -, wk model -");
    assert_eq!(usage_summary(&view), "-");
}

#[test]
fn agy_windows_are_a_session_and_a_week_with_no_model_window() {
    let readings = [
        reading("Gemini Models Five Hour Limit Remaining", 7.0),
        reading("Gemini Models Weekly Limit Remaining", 50.0),
    ];
    let view = json!({"windows": snapshot_windows(&windows_of(Tool::Agy, &readings, now()))});
    assert_eq!(usage_detail(&view).unwrap(), "5h 7%, wk 50%, wk model na");
}

#[test]
fn a_local_profile_has_no_window_and_shows_local() {
    let mut inputs = inputs(Some(UsageRecord {
        capacity: "full".into(),
        tool: None,
        percent: None,
        resets_at: None,
        measured_at: "2026-12-06T20:00:00Z".into(),
        endpoint: Some("up".into()),
        windows: Some(Vec::new()),
    }));
    let value = crate::host::snapshot(&inputs);
    assert_eq!(value["windows"], json!([]));
    assert_eq!(usage_summary(&value), "local");
    assert_eq!(usage_detail(&value).unwrap(), "local");
    // No record at all is not local: no reading, `usage -`.
    inputs.usage = None;
    let value = crate::host::snapshot(&inputs);
    assert!(value["windows"].is_null());
    assert_eq!(usage_summary(&value), "-");
    assert_eq!(usage_detail(&value), None);
}

/// A claude profile with a usage note, as `coor preflight` builds it with no `--tool` and no marker.
fn claude_note() -> UsageNote {
    UsageNote {
        tool: Tool::Claude,
        used: Some(99.0),
        reset: None,
        windows: windows_of(Tool::Claude, &claude_readings(), now()),
    }
}

fn saved(endpoint: Option<&'static str>, outcome: &Outcome) -> UsageRecord {
    let home = crate::preflight_tests::temp();
    let settings = crate::settings::Settings {
        home: home.clone(),
        endpoint: crate::endpoint::Endpoint::parse("https://example.invalid").unwrap(),
        channel: crate::channel::Channel::parse("example/repo").unwrap(),
        agent_id: Some("agent-1".into()),
        groups: vec![],
    };
    let flags = crate::settings::Overrides::default();
    crate::host::save_preflight(
        &home,
        Some(settings.clone()),
        &flags,
        &|_: &str| None,
        outcome,
        Some(&claude_note()),
        endpoint,
    );
    crate::host::read_usage(&crate::host::usage_path(
        &home,
        &settings.channel,
        "agent-1",
    ))
    .unwrap()
}

#[test]
fn a_local_model_is_local_with_an_up_endpoint_and_with_a_down_one() {
    let up = saved(Some("up"), &Outcome::Ready(crate::preflight::Level::Full));
    let down = saved(Some("down"), &Outcome::wait("endpoint down", None));
    for record in [up, down] {
        // A resolved claude tool (the default) must not give a local model the claude windows.
        assert_eq!(record.windows, Some(Vec::new()));
        assert!(record.tool.is_none() && record.percent.is_none() && record.resets_at.is_none());
        let value = crate::host::snapshot(&inputs(Some(record)));
        assert_eq!(usage_summary(&value), "local");
    }
    // A host with no local model keeps the three windows of its tool.
    let sub = saved(None, &Outcome::Ready(crate::preflight::Level::Full));
    assert_eq!(sub.windows.unwrap().len(), 3);
}

#[test]
fn a_sonnet_only_line_is_the_model_week_and_the_old_usage_is_the_highest_window() {
    let readings = [
        reading("Current session", 13.0),
        reading("Current week (all models)", 3.0),
        reading("Current week (Sonnet only)", 41.0),
    ];
    let windows = windows_of(Tool::Claude, &readings, now());
    let model = windows.iter().find(|w| w.window == "week_model").unwrap();
    assert_eq!(
        (model.model.as_deref(), model.percent),
        (Some("sonnet"), Some(41.0))
    );
    let view = json!({"windows": snapshot_windows(&windows)});
    assert_eq!(usage_detail(&view).unwrap(), "5h 13%, wk 3%, wk sonnet 41%");
    assert_eq!(usage_summary(&view), "wk sonnet 41%");
}

#[test]
fn the_old_usage_value_is_the_highest_window() {
    let record = record_of(Tool::Claude, &claude_readings());
    let value = crate::host::snapshot(&inputs(Some(record)));
    assert_eq!(value["usage"]["percent"], 99.0);
    assert_eq!(value["usage"]["tool"], "claude");
    assert_eq!(value["windows"].as_array().unwrap().len(), 3);
}

#[test]
fn a_damaged_window_is_dropped_alone() {
    let mut records = windows_of(Tool::Claude, &claude_readings(), now());
    records[0].percent = Some(101.0);
    records[1].measured_at = "yesterday".into();
    let windows = snapshot_windows(&records);
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0]["window"], "week_model");
    // The bounds of percent: 0 and 100 stay; a value out of range, NaN, a duplicate, a bad model and a
    // model on a window that has none go.
    let kept = snapshot_windows(&[
        make("session_5h", None, 0.0),
        make("week", None, 100.0),
        make("week", None, 100.0),
        make("week_model", Some("a b"), 5.0),
        make("week_model", None, 5.0),
        make("week", Some("fable"), 5.0),
        make("session_5h", None, -0.1),
        make("session_5h", None, f64::NAN),
        make("fortnight", None, 5.0),
    ]);
    assert_eq!(kept.len(), 2);
}

#[test]
fn a_full_window_list_fits_the_body_limit_of_the_broker() {
    let records: Vec<WindowRecord> = (0..MAX_WINDOWS)
        .map(|n| WindowRecord {
            resets_at: Some("2026-12-08T00:00:00Z".into()),
            ..make(
                "week_model",
                Some(&format!("a-long-model-name-{n:02}x")),
                99.9,
            )
        })
        .collect();
    let mut record = record_of(Tool::Claude, &claude_readings());
    record.windows = Some(records);
    let body = crate::host::snapshot(&inputs(Some(record))).to_string();
    assert!(body.len() < 2048, "{} bytes", body.len());
}

#[test]
fn the_window_list_is_capped() {
    let records: Vec<WindowRecord> = (0..10)
        .map(|n| make("week_model", Some(&format!("m{n}")), 1.0))
        .collect();
    assert_eq!(snapshot_windows(&records).len(), MAX_WINDOWS);
}

#[test]
fn an_old_record_without_windows_parses_and_sends_null() {
    let old: UsageRecord = serde_json::from_str(
        r#"{"capacity":"full","tool":"claude","percent":61.0,"resets_at":null,"measured_at":"2026-12-06T20:00:00Z"}"#,
    )
    .unwrap();
    assert_eq!(old.windows, None);
    let value = crate::host::snapshot(&inputs(Some(old)));
    assert!(value["windows"].is_null());
    assert_eq!(usage_summary(&value), "claude 61%");
}
