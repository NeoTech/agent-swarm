//! Tests of the codex and grok usage files of `coor preflight --tool` (NeoTech/agent-swarm#506) with real-shaped inputs: a Codex session line, a grok usage JSON file, and stale, oversized and broken files; format in docs/protocol.md, section 25.

use std::path::Path;

use crate::preflight::*;
use crate::preflight_note::tool_usage_note_with;
use crate::preflight_tests::{temp, wait_reason};
use crate::preflight_tool::*;
use crate::preflight_usage::*;
use crate::preflight_usage_file::*;
use crate::preflight_usage_tests::{canned, now, ts};

/// A Codex `token_count` session line: the `primary` window is the week,
/// `resets_at` is Unix seconds (2026-12-08T17:12:37Z).
const CODEX_WEEK: &str = r#"{"timestamp":"2026-12-03T19:30:00.512Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":120345,"cached_input_tokens":98304,"output_tokens":2210,"reasoning_output_tokens":1024,"total_tokens":122555},"model_context_window":272000},"rate_limits":{"primary":{"used_percent":41.0,"window_minutes":10080,"resets_at":1796749957},"secondary":null}}}"#;

/// The older line form: a 5-hour `primary` and a weekly `secondary`, with
/// `resets_in_seconds` from the line time (19:00 + 3 h = 22:00).
const CODEX_TWO: &str = r#"{"timestamp":"2026-12-03T19:00:00Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"used_percent":12.5,"window_minutes":300,"resets_in_seconds":10800},"secondary":{"used_percent":96.0,"window_minutes":10080,"resets_in_seconds":86400}}}}"#;

/// The grok usage file that an operator tool writes.
const GROK: &str = r#"{"pct": 41, "reset": "2026-12-08T17:12:37Z", "at": "2026-12-03T19:05:00Z"}"#;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A codex profile that reads `dir`.
fn codex_at(dir: &Path) -> Profile {
    Profile {
        path: Some(dir.display().to_string()),
        ..builtin(Tool::Codex)
    }
}

#[test]
fn a_real_codex_line_gives_the_weekly_reading_and_the_pace_check() {
    let profile = builtin(Tool::Codex);
    let readings = parse_codex_tail(CODEX_WEEK, None, &profile, now()).unwrap();
    assert_eq!(
        readings,
        [Reading {
            label: "Weekly limit".into(),
            used: 41.0,
            reset: Some(ts("2026-12-08T17:12:37Z")),
        }]
    );
    assert_eq!(
        judge(&readings, &profile, now()).outcome,
        Outcome::Ready(Level::Full)
    );
    // 41 % used with 30 % of the week gone is over the line + 10.
    let paced = Profile {
        pace_margin: Some(10.0),
        pace_action: PaceAction::Wait,
        ..profile
    };
    let line = judge(&readings, &paced, now()).outcome.line();
    assert!(
        line.starts_with(
            "WAIT pace: codex Weekly limit 41% used, 30% of the week gone (margin 10) retry="
        ),
        "{line}"
    );
}

#[test]
fn the_older_codex_line_gives_both_windows_and_the_95_limit() {
    let profile = builtin(Tool::Codex);
    let text =
        format!("{CODEX_WEEK}\n{CODEX_TWO}\n{{\"timestamp\":\"x\",\"type\":\"turn_context\"}}\n");
    // The last line with rate_limits counts; a later line without them does not.
    let readings = parse_codex_tail(&text, None, &profile, now()).unwrap();
    let labels: Vec<(&str, f64)> = readings
        .iter()
        .map(|r| (r.label.as_str(), r.used))
        .collect();
    assert_eq!(labels, [("Session limit", 12.5), ("Weekly limit", 96.0)]);
    assert_eq!(readings[0].reset, Some(ts("2026-12-03T22:00:00Z")));
    assert_eq!(
        judge(&readings, &profile, now()).outcome.line(),
        "WAIT usage: codex via session log: Weekly limit 96% used retry=82800"
    );
    // 85 % gives review-only.
    let review = CODEX_TWO.replace("96.0", "88");
    let readings = parse_codex_tail(&review, None, &profile, now()).unwrap();
    assert_eq!(
        judge(&readings, &profile, now()).outcome,
        Outcome::Ready(Level::ReviewOnly)
    );
}

#[test]
fn a_codex_window_whose_reset_has_passed_counts_as_a_new_window() {
    let profile = builtin(Tool::Codex);
    // The week was full at 18:50, then it reset at 19:00: no WAIT for ever on
    // an old line. (A line time after its reset is usage unknown: see
    // a_codex_reset_before_the_line_time_is_usage_unknown.)
    let old = CODEX_WEEK
        .replace("2026-12-03T19:30", "2026-12-03T18:50")
        .replace("41.0", "99")
        .replace("1796749957", "1796324400");
    let readings = parse_codex_tail(&old, None, &profile, now()).unwrap();
    assert_eq!((readings[0].used, readings[0].reset), (0.0, None));
}

#[test]
fn a_bad_or_stale_codex_line_is_usage_unknown() {
    let profile = builtin(Tool::Codex);
    let err = |text: &str| parse_codex_tail(text, None, &profile, now()).unwrap_err();
    assert_eq!(err(""), "no rate_limits in the codex session file");
    assert_eq!(
        err("{\"rate_limits\": not json"),
        "no rate_limits in the codex session file"
    );
    assert_eq!(
        err(&CODEX_WEEK.replace("2026-12-03T19:30", "2026-11-25T19:30")),
        "codex rate_limits is older than max_age (604800 s)"
    );
    assert_eq!(
        err(&CODEX_WEEK.replace("2026-12-03T19:30", "2026-12-03T23:30")),
        "codex rate_limits time is in the future"
    );
    assert_eq!(
        err(&CODEX_WEEK.replace("41.0", "-1")),
        "codex primary has no used_percent"
    );
    assert_eq!(
        err(&CODEX_WEEK.replace("41.0", "\"41\"")),
        "codex primary has no used_percent"
    );
    assert_eq!(
        err(&CODEX_WEEK.replace(",\"resets_at\":1796749957", "")),
        "codex primary has no reset time"
    );
    // A line without a timestamp takes the file time.
    let bare = r#"{"rate_limits":{"primary":{"used_percent":5,"resets_at":1796749957}}}"#;
    assert_eq!(err(bare), "codex rate_limits have no time");
    let old_file = Some(ts("2026-11-01T00:00:00Z"));
    assert!(parse_codex_tail(bare, old_file, &profile, now()).is_err());
    let readings = parse_codex_tail(bare, Some(now()), &profile, now()).unwrap();
    assert_eq!(readings[0].label, "Weekly limit");
}

#[test]
fn the_newest_codex_session_file_is_read_from_its_tail() {
    let dir = temp();
    let sessions = dir.join("sessions");
    let profile = codex_at(&sessions);
    // No folder and no file: usage unknown, a WAIT by default.
    let check = usage_check(&profile, None, now(), &canned("unused"));
    assert_eq!(
        check.outcome.line(),
        "WAIT usage unknown: no codex session file retry=600"
    );
    let aged = |path: &Path, text: &str, hours_ago: u64| {
        write(path, text);
        let at = std::time::SystemTime::now() - std::time::Duration::from_secs(hours_ago * 3600);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    };
    // Day 10 is after day 9 (numbers, not text). The file of day 9 is older.
    let newest = sessions.join("2026/12/10/rollout-b.jsonl");
    aged(&sessions.join("2026/12/9/rollout-a.jsonl"), CODEX_TWO, 2);
    aged(&newest, &format!("{}\n{CODEX_WEEK}\n", "x".repeat(9000)), 1);
    // Only the two newest day folders count: a newer file in an older folder does not.
    aged(&sessions.join("2026/11/30/rollout-c.jsonl"), CODEX_TWO, 0);
    assert_eq!(newest_session(&sessions).unwrap().unwrap(), newest);
    // A session of yesterday that still writes is newer than the file of today.
    aged(&sessions.join("2026/12/9/rollout-a.jsonl"), CODEX_TWO, 0);
    assert_eq!(
        newest_session(&sessions).unwrap().unwrap(),
        sessions.join("2026/12/9/rollout-a.jsonl")
    );
    aged(&sessions.join("2026/12/9/rollout-a.jsonl"), CODEX_TWO, 2);
    let small = Profile {
        max_bytes: 4096,
        ..profile.clone()
    };
    let check = usage_check(&small, None, now(), &canned("unused"));
    assert_eq!(check.outcome, Outcome::Ready(Level::Full));
    assert_eq!(check.detail, "Weekly limit 41% used");
    // A line longer than max_bytes is skipped, and the read stops at
    // 16 x max_bytes: usage unknown.
    let tiny = Profile {
        max_bytes: 100,
        ..profile
    };
    assert_eq!(
        wait_reason(&usage_check(&tiny, None, now(), &canned("unused")).outcome),
        "usage unknown: no rate_limits in the last 1600 bytes of the codex session files"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_grok_file_gives_the_weekly_reading() {
    let profile = builtin(Tool::Grok);
    let readings = parse_usage_json(GROK.as_bytes(), &profile, now()).unwrap();
    assert_eq!(
        readings,
        [Reading {
            label: "Weekly limit".into(),
            used: 41.0,
            reset: Some(ts("2026-12-08T17:12:37Z")),
        }]
    );
    let full = GROK.replace("41", "97");
    let readings = parse_usage_json(full.as_bytes(), &profile, now()).unwrap();
    assert_eq!(
        judge(&readings, &profile, now()).outcome.line(),
        "WAIT usage: grok via usage file: Weekly limit 97% used retry=86400"
    );
}

#[test]
fn a_broken_stale_or_oversized_grok_file_is_never_ready() {
    let dir = temp();
    let file = dir.join("usage.json");
    let profile = Profile {
        path: Some(file.display().to_string()),
        ..builtin(Tool::Grok)
    };
    let reason = |text: Option<&str>, p: &Profile| {
        if let Some(text) = text {
            write(&file, text);
        }
        let check = usage_check(p, None, now(), &canned("unused"));
        wait_reason(&check.outcome).to_string()
    };
    assert_eq!(reason(None, &profile), "usage unknown: no usage file");
    for (text, why) in [
        ("{\"pct\": 41", "usage file is not valid JSON"),
        ("[41]", "usage file has no percent 'pct'"),
        (
            &GROK.replace("41", "\"41\""),
            "usage file has no percent 'pct'",
        ),
        (&GROK.replace("41", "NaN"), "usage file is not valid JSON"),
        (
            &GROK.replace("\"at\"", "\"when\""),
            "usage file has no RFC 3339 'at'",
        ),
        (
            &GROK.replace("2026-12-08T17:12:37Z", "next week"),
            "usage file 'reset' is not RFC 3339 or '<Month> <day>, <HH:MM>'",
        ),
        (
            &GROK.replace("19:05", "17:59"),
            "usage file is older than max_age (7200 s)",
        ),
        (
            &GROK.replace("2026-12-03T19:05", "2026-12-04T19:05"),
            "usage file time is in the future",
        ),
    ] {
        assert_eq!(
            reason(Some(text), &profile),
            format!("usage unknown: {why}"),
            "{text}"
        );
    }
    let big = format!("{GROK}{}", " ".repeat(70_000));
    assert_eq!(
        reason(Some(&big), &profile),
        "usage unknown: usage file is over 65536 bytes"
    );
    // Bad UTF-8 is not JSON.
    std::fs::write(&file, b"{\"pct\": \xff}").unwrap();
    assert_eq!(
        reason(None, &profile),
        "usage unknown: usage file is not valid JSON"
    );
    // unknown_action changes the result only when the user sets it.
    let review = Profile {
        unknown_action: UnknownAction::ReviewOnly,
        ..profile.clone()
    };
    let check = usage_check(&review, None, now(), &canned("unused"));
    assert_eq!(check.outcome, Outcome::Ready(Level::ReviewOnly));
    write(&file, GROK);
    let check = usage_check(&profile, None, now(), &canned("unused"));
    assert_eq!(check.outcome, Outcome::Ready(Level::Full));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_file_paths_come_from_the_environment_and_the_profile() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |key: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.to_string())
        }
    };
    let codex = builtin(Tool::Codex);
    let grok = builtin(Tool::Grok);
    let home = env(&[("HOME", "/h")]);
    let both = env(&[("HOME", "/h"), ("CODEX_HOME", "/c")]);
    assert_eq!(
        resolve_path(&codex, &home),
        Some(Path::new("/h/.codex/sessions").into())
    );
    assert_eq!(
        resolve_path(&codex, &both),
        Some(Path::new("/c/sessions").into())
    );
    assert_eq!(
        resolve_path(&grok, &both),
        Some(Path::new("/h/.grok/usage.json").into())
    );
    assert_eq!(resolve_path(&grok, &env(&[])), None);
    let set = Profile {
        path: Some("~/x/grok.json".into()),
        ..grok.clone()
    };
    assert_eq!(
        resolve_path(&set, &home),
        Some(Path::new("/h/x/grok.json").into())
    );
    // No home folder: usage unknown, a WAIT.
    let table = UsageTable::default();
    let none = |_: &str| None;
    let (check, note) = tool_usage_note_with(
        &table,
        Some(Given::Flag(Tool::Grok)),
        None,
        &none,
        now(),
        &canned("unused"),
    );
    assert_eq!(
        check.unwrap().outcome.line(),
        "WAIT usage unknown: no home folder for the usage file retry=600"
    );
    assert_eq!(note.unwrap().used, None);
}

#[test]
fn the_file_keys_of_config_toml_are_checked() {
    let table = |text: &str| toml::from_str::<UsageTable>(text).unwrap();
    let set = table("[grok]\npath = \"/srv/grok.json\"\nmax_age = 600\nmax_bytes = 1024\nunknown_action = \"review-only\"\n");
    assert_eq!(set.check(), Ok(()));
    let grok = set.profile(Tool::Grok);
    assert_eq!(
        (
            grok.path.as_deref(),
            grok.max_age,
            grok.max_bytes,
            grok.unknown_action
        ),
        (Some("/srv/grok.json"), 600, 1024, UnknownAction::ReviewOnly)
    );
    // A claude profile switched to the grok form gets the file defaults.
    let moved =
        table("[claude]\nformat = \"usage-json\"\npath = \"/srv/c.json\"\n").profile(Tool::Claude);
    assert_eq!((moved.max_age, moved.max_bytes), (7200, 65536));
    for (bad, why) in [
        (
            "[grok]\nmax_age = 0\n",
            "grok: max_age must be 1 second or more",
        ),
        (
            "[codex]\nmax_bytes = 0\n",
            "codex: max_bytes must be 1 to 67108864",
        ),
        (
            "[codex]\nmax_bytes = 67108865\n",
            "codex: max_bytes must be 1 to 67108864",
        ),
        (
            "[claude]\npath = \"/x\"\n",
            "claude: path, max_age and max_bytes need format codex-sessions or usage-json",
        ),
    ] {
        assert_eq!(table(bad).check(), Err(why.to_string()), "{bad}");
    }
}
