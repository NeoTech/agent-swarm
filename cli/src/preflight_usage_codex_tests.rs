//! Tests of the Codex session file scan of `coor preflight --tool codex` (NeoTech/agent-swarm#506): a newest file with no `rate_limits` line falls back to the next file, and a `rate_limits` line before a long tool output is found; format in docs/protocol.md, section 25.

use std::path::Path;

use crate::preflight::*;
use crate::preflight_tests::{temp, wait_reason};
use crate::preflight_tool::*;
use crate::preflight_usage::*;
use crate::preflight_usage_file::parse_codex_tail;
use crate::preflight_usage_tests::{canned, now};

/// A recorded Codex `token_count` line: weekly window 41 % used.
const CODEX_WEEK: &str = r#"{"timestamp":"2026-12-03T19:30:00.512Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"used_percent":41.0,"window_minutes":10080,"resets_at":1796749957},"secondary":null}}}"#;

/// The first lines of a session that stopped before its first `token_count` event.
const NO_TURN: &str = r#"{"timestamp":"2026-12-03T19:50:00Z","type":"session_meta","payload":{"id":"s2","cwd":"/w"}}
{"timestamp":"2026-12-03T19:50:01Z","type":"turn_context","payload":{"model":"gpt"}}
"#;

/// Write `text` to `path` and set its change time `minutes_ago`.
fn aged(path: &Path, text: &str, minutes_ago: u64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    let at = std::time::SystemTime::now() - std::time::Duration::from_secs(minutes_ago * 60);
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

fn codex_at(dir: &Path) -> Profile {
    Profile {
        path: Some(dir.display().to_string()),
        ..builtin(Tool::Codex)
    }
}

#[test]
fn a_newest_session_with_no_finished_turn_falls_back_to_the_next_file() {
    let dir = temp();
    let sessions = dir.join("sessions");
    let profile = codex_at(&sessions);
    aged(
        &sessions.join("2026/12/03/rollout-a.jsonl"),
        &format!("{CODEX_WEEK}\n"),
        30,
    );
    aged(&sessions.join("2026/12/03/rollout-b.jsonl"), NO_TURN, 5);
    let check = usage_check(&profile, None, now(), &canned("unused"));
    assert_eq!(check.outcome, Outcome::Ready(Level::Full));
    assert_eq!(check.detail, "Weekly limit 41% used");
    // A newer file that has a reading wins, also a full one: no fallback past it.
    let full = CODEX_WEEK.replace("41.0", "97");
    aged(
        &sessions.join("2026/12/03/rollout-b.jsonl"),
        &format!("{NO_TURN}{full}\n"),
        5,
    );
    assert_eq!(
        usage_check(&profile, None, now(), &canned("unused"))
            .outcome
            .line(),
        "WAIT usage: codex via session log: Weekly limit 97% used retry=86400"
    );
    // A stale reading in the newest file is usage unknown; an older file does not replace it.
    let stale = CODEX_WEEK.replace("2026-12-03T19:30", "2026-11-20T19:30");
    aged(
        &sessions.join("2026/12/03/rollout-b.jsonl"),
        &format!("{stale}\n"),
        5,
    );
    assert_eq!(
        wait_reason(&usage_check(&profile, None, now(), &canned("unused")).outcome),
        "usage unknown: codex rate_limits is older than max_age (604800 s)"
    );
    // A null `rate_limits` or a null `primary` in the newest file is usage
    // unknown too: the older file at 41 % does not replace it, and neither
    // does a full reading earlier in the same file (review of PR #507).
    let window = r#"{"used_percent":41.0,"window_minutes":10080,"resets_at":1796749957}"#;
    let limits = format!(r#""rate_limits":{{"primary":{window},"secondary":null}}"#);
    for (newest, why) in [
        (
            CODEX_WEEK.replace(&limits, r#""rate_limits":null"#),
            "codex rate_limits are not an object",
        ),
        (
            CODEX_WEEK.replace(&format!(r#""primary":{window}"#), r#""primary":null"#),
            "codex rate_limits have no primary",
        ),
    ] {
        assert_ne!(newest, CODEX_WEEK);
        aged(
            &sessions.join("2026/12/03/rollout-b.jsonl"),
            &format!("{full}\n{newest}\n"),
            5,
        );
        assert_eq!(
            wait_reason(&usage_check(&profile, None, now(), &canned("unused")).outcome),
            format!("usage unknown: {why}"),
            "{newest}"
        );
    }
    // No file with a reading at all: usage unknown.
    aged(&sessions.join("2026/12/03/rollout-a.jsonl"), NO_TURN, 30);
    aged(&sessions.join("2026/12/03/rollout-b.jsonl"), NO_TURN, 5);
    assert_eq!(
        wait_reason(&usage_check(&profile, None, now(), &canned("unused")).outcome),
        "usage unknown: no rate_limits in the codex session files"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_codex_reset_before_the_line_time_is_usage_unknown() {
    let profile = builtin(Tool::Codex);
    // Line time 2026-12-03T19:30:00.512Z; 18:30:00Z is Unix 1796322600.
    let window = r#""used_percent":41.0,"window_minutes":10080,"resets_at":1796749957"#;
    let full = |reset: &str| CODEX_WEEK.replace(window, &format!(r#""used_percent":99,{reset}"#));
    // One hour before the line time, as Unix seconds, RFC 3339 or a negative
    // `resets_in_seconds`: the reading contradicts itself (review of PR #507).
    for reset in [
        r#""resets_at":1796322600"#,
        r#""resets_at":"2026-12-03T18:30:00Z""#,
        r#""resets_in_seconds":-3600"#,
    ] {
        let line = full(reset);
        assert_ne!(line, CODEX_WEEK);
        assert_eq!(
            parse_codex_tail(&line, None, &profile, now()).unwrap_err(),
            "codex primary reset is before its reading time",
            "{line}"
        );
    }
    // Within 60 s before the line time it still is a passed window (0 %).
    let edge = full(r#""resets_at":"2026-12-03T19:29:01Z""#);
    let read = parse_codex_tail(&edge, None, &profile, now()).unwrap();
    assert_eq!(read[0].used, 0.0);
}

#[test]
fn a_reset_before_the_file_time_of_a_line_with_no_timestamp_is_a_new_window() {
    let profile = builtin(Tool::Codex);
    // No line `timestamp`: the file time (now) is only the latest time of the
    // line. A reset one hour before it can be after the line, so it is a new
    // window (0 %), not usage unknown that lasts to max_age (fourth review of
    // PR #507).
    let file_time = Some(now());
    let past = now().as_second() - 3600;
    let bare =
        |reset: &str| format!(r#"{{"rate_limits":{{"primary":{{"used_percent":99,{reset}}}}}}}"#);
    for reset in [
        format!(r#""resets_at":{past}"#),
        format!(
            r#""resets_at":"{}""#,
            jiff::Timestamp::from_second(past).unwrap()
        ),
    ] {
        let read = parse_codex_tail(&bare(&reset), file_time, &profile, now()).unwrap();
        assert_eq!(read[0].used, 0.0, "{reset}");
        assert_eq!(read[0].reset, None, "{reset}");
    }
    // A negative `resets_in_seconds` counts from the reading time itself, so
    // it still contradicts the reading.
    assert_eq!(
        parse_codex_tail(
            &bare(r#""resets_in_seconds":-3600"#),
            file_time,
            &profile,
            now()
        )
        .unwrap_err(),
        "codex primary reset is before its reading time"
    );
    // A future reset keeps its percent.
    let ahead = format!(r#""resets_at":{}"#, now().as_second() + 3600);
    let read = parse_codex_tail(&bare(&ahead), file_time, &profile, now()).unwrap();
    assert_eq!(read[0].used, 99.0);
}

#[test]
fn a_reading_before_a_long_tool_output_is_found() {
    let dir = temp();
    let sessions = dir.join("sessions");
    let profile = Profile {
        max_bytes: 4096,
        ..codex_at(&sessions)
    };
    // The reading, then 20 KiB of tool output lines and one 10 KiB line: the
    // last `max_bytes` have no reading.
    let output = format!(
        "{{\"type\":\"response_item\",\"o\":\"{}\"}}\n",
        "y".repeat(200)
    );
    let text = format!(
        "{CODEX_WEEK}\n{}{{\"o\":\"{}\"}}\n",
        output.repeat(100),
        "z".repeat(10_000)
    );
    let file = sessions.join("2026/12/03/rollout-a.jsonl");
    aged(&file, &text, 1);
    let check = usage_check(&profile, None, now(), &canned("unused"));
    assert_eq!(check.outcome, Outcome::Ready(Level::Full));
    assert_eq!(check.detail, "Weekly limit 41% used");
    // A reading split over two parts of the read is found whole.
    for pad in [1, 100, 300, 4000] {
        let text = format!("{}\n{CODEX_WEEK}\n{}", "p".repeat(pad), output.repeat(30));
        aged(&file, &text, 1);
        let check = usage_check(&profile, None, now(), &canned("unused"));
        assert_eq!(check.outcome, Outcome::Ready(Level::Full), "pad {pad}");
    }
    // Over the read budget (16 x max_bytes) the result is usage unknown, not READY.
    aged(&file, &format!("{CODEX_WEEK}\n{}", output.repeat(400)), 1);
    assert_eq!(
        wait_reason(&usage_check(&profile, None, now(), &canned("unused")).outcome),
        "usage unknown: no rate_limits in the last 65536 bytes of the codex session files"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
