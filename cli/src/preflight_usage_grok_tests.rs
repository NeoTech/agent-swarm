//! Tests of the grok usage JSON of `coor preflight --tool grok` (NeoTech/agent-swarm#506) with the recorded form of the grok reader: `ok`, the screen form of `reset`, and the usage command source; format in docs/protocol.md, section 25.

use std::time::Duration;

use jiff::tz::{self, TimeZone};

use crate::preflight::*;
use crate::preflight_tests::wait_reason;
use crate::preflight_tool::*;
use crate::preflight_usage::*;
use crate::preflight_usage_file::*;
use crate::preflight_usage_tests::{canned, now, ts};

/// The output of the grok tmux reader (issue #506, comment 7723604249): the
/// screen text of `reset` has a month name, a day and a 24 h local time.
const READER_OK: &str = r#"{"ok": true, "pct": 41, "reset": "December 8, 17:12", "at": "2026-12-03T19:05:00.123Z", "err": null}"#;

/// The reader could not read the screen and wrote a placeholder `pct`.
const READER_FAILED: &str = r#"{"ok": false, "pct": 0, "reset": "2026-12-08T17:12:37Z", "at": "2026-12-03T19:05:00Z", "err": "screen not read"}"#;

/// A host at UTC-5 with no daylight saving time, so that the test does not
/// depend on the time zone of the machine.
fn host() -> TimeZone {
    TimeZone::fixed(tz::offset(-5))
}

fn parse(text: &str) -> Result<Vec<Reading>, String> {
    parse_usage_json_in(text.as_bytes(), &builtin(Tool::Grok), now(), Some(&host()))
}

#[test]
fn ok_false_or_a_bad_ok_is_usage_unknown_and_never_ready() {
    assert_eq!(
        parse(READER_FAILED).unwrap_err(),
        "the usage reader failed (ok: false)"
    );
    for bad in ["\"yes\"", "1", "null"] {
        let text = READER_OK.replace("\"ok\": true", &format!("\"ok\": {bad}"));
        assert_eq!(
            parse(&text).unwrap_err(),
            "usage file has an 'ok' that is not true or false",
            "{text}"
        );
    }
    // ok: true with no pct is usage unknown too.
    assert_eq!(
        parse(&READER_OK.replace("\"pct\": 41, ", "")).unwrap_err(),
        "usage file has no percent 'pct'"
    );
    // The reason never holds the `err` text of the reader.
    let check = command_check(&builtin(Tool::Grok), Ok(READER_FAILED.into()), now());
    assert_eq!(
        check.0.outcome.line(),
        "WAIT usage unknown: the usage reader failed (ok: false) retry=600"
    );
    // A missing `ok` is the plain file form and still reads.
    let plain = r#"{"pct": 41, "reset": "2026-12-08T17:12:37Z", "at": "2026-12-03T19:05:00Z"}"#;
    assert_eq!(parse(plain).unwrap()[0].used, 41.0);
}

#[test]
fn the_screen_form_of_reset_is_read_in_host_local_time() {
    let readings = parse(READER_OK).unwrap();
    assert_eq!(
        readings,
        [Reading {
            label: "Weekly limit".into(),
            used: 41.0,
            // 17:12 at UTC-5 is 22:12 UTC.
            reset: Some(ts("2026-12-08T22:12:00Z")),
        }]
    );
    assert_eq!(
        judge(&readings, &builtin(Tool::Grok), now()).outcome,
        Outcome::Ready(Level::Full)
    );
    let full = READER_OK.replace("41", "97");
    assert_eq!(
        judge(&parse(&full).unwrap(), &builtin(Tool::Grok), now())
            .outcome
            .line(),
        "WAIT usage: grok via usage file: Weekly limit 97% used retry=86400"
    );
    // The RFC 3339 form still reads.
    let iso = READER_OK.replace("December 8, 17:12", "2026-12-08T17:12:37Z");
    assert_eq!(
        parse(&iso).unwrap()[0].reset,
        Some(ts("2026-12-08T17:12:37Z"))
    );
    // A three-letter month and no comma read too.
    let short = READER_OK.replace("December 8, 17:12", "dec 8 17:12");
    assert_eq!(parse(&short).unwrap(), readings);
}

#[test]
fn the_screen_reset_takes_the_year_of_the_next_such_time() {
    let at = |text: &str| parse_screen_reset(text, ts("2026-12-30T12:00:00Z"), &host());
    // After the year turn: next year.
    assert_eq!(at("January 2, 09:00"), Some(ts("2027-01-02T14:00:00Z")));
    // The same year.
    assert_eq!(at("December 31, 00:20"), Some(ts("2026-12-31T05:20:00Z")));
    // The minute of `at` is this reset (the screen shows no seconds), and
    // seven days after `at` is still this week.
    assert_eq!(at("December 30, 07:00"), Some(ts("2026-12-30T12:00:00Z")));
    assert_eq!(at("December 30, 06:59"), Some(ts("2026-12-30T11:59:00Z")));
    assert_eq!(at("January 6, 07:00"), Some(ts("2027-01-06T12:00:00Z")));
    // Outside the week after `at` is no reset: the screen always shows a
    // future reset, so the reader has another time zone or date (review of
    // PR #507). Before `at`, the next year is not taken either.
    for wrong in [
        "December 30, 06:58",
        "December 28, 06:00",
        "January 6, 07:01",
    ] {
        assert_eq!(at(wrong), None, "{wrong}");
    }
    let passed =
        r#"{"ok": true, "pct": 99, "reset": "December 3, 13:30", "at": "2026-12-03T19:05:00Z"}"#;
    assert_eq!(
        parse(passed).unwrap_err(),
        "usage file screen-form 'reset' is not in the week after 'at'"
    );
    // A reset in the week whose time has passed by `now` still counts as 0 %.
    let rolled =
        r#"{"ok": true, "pct": 99, "reset": "December 3, 14:30", "at": "2026-12-03T19:05:00Z"}"#;
    let later = ts("2026-12-03T20:00:00Z");
    let read = parse_usage_json_in(
        rolled.as_bytes(),
        &builtin(Tool::Grok),
        later,
        Some(&host()),
    );
    assert_eq!(read.unwrap()[0].used, 0.0);
    // February 29 exists only in a leap year: in 2027 it is no date (usage unknown).
    let feb = |at_text: &str| parse_screen_reset("February 29, 10:00", ts(at_text), &host());
    assert_eq!(feb("2027-02-25T12:00:00Z"), None);
    let leap = parse_screen_reset("Feb 29, 10:00", ts("2028-02-25T12:00:00Z"), &host());
    assert_eq!(leap, Some(ts("2028-02-29T15:00:00Z")));
    for bad in [
        "Decembr 8, 17:12",
        "De 8, 17:12",
        "December 32, 17:12",
        "December 8, 24:00",
        "December 8, 17:60",
        "December 8, 5pm",
        "December 8",
        "December 8, 17:12 UTC",
        "December +8, 17:12",
        "",
    ] {
        assert_eq!(at(bad), None, "{bad}");
    }
    assert_eq!(
        parse(&READER_OK.replace("December 8, 17:12", "next week")).unwrap_err(),
        "usage file 'reset' is not RFC 3339 or '<Month> <day>, <HH:MM>'"
    );
    // A host with no known time zone cannot read the screen form.
    assert_eq!(
        parse_usage_json_in(READER_OK.as_bytes(), &builtin(Tool::Grok), now(), None).unwrap_err(),
        "no local time zone for the screen form of 'reset'"
    );
}

#[test]
fn an_rfc3339_reset_before_at_is_usage_unknown_never_a_new_window() {
    // 99 % read at 19:05 with a reset at 14:05 the same day: the reader saw
    // 99 % after the reset that it reports (review of PR #507).
    let before =
        r#"{"ok": true, "pct": 99, "reset": "2026-12-03T14:05:00Z", "at": "2026-12-03T19:05:00Z"}"#;
    assert_eq!(
        parse(before).unwrap_err(),
        "usage file reset is before its reading time"
    );
    let profile = table_command();
    let check = usage_check(&profile, None, now(), &canned(before));
    assert_eq!(
        check.outcome.line(),
        "WAIT usage unknown: usage file reset is before its reading time retry=600"
    );
    // Up to 60 s before `at` is the same minute: a new window at 0 % by `now`.
    let edge = before.replace("14:05:00", "19:04:00");
    assert_eq!(parse(&edge).unwrap()[0].used, 0.0);
    let over = before.replace("14:05:00", "19:03:59");
    assert!(parse(&over).is_err(), "{over}");
    // A reset after `at` that has passed by `now` is still a new window (0 %).
    let passed = before.replace("14:05:00", "19:10:00");
    let later = ts("2026-12-03T20:00:00Z");
    let read = parse_usage_json_in(
        passed.as_bytes(),
        &builtin(Tool::Grok),
        later,
        Some(&host()),
    );
    assert_eq!(read.unwrap()[0].used, 0.0);
}

fn table_command() -> Profile {
    toml::from_str::<UsageTable>("[grok]\ncommand = [\"grok-usage\"]\n")
        .unwrap()
        .profile(Tool::Grok)
}

/// A usage `path` that is a named pipe gives usage unknown at once; it does
/// not wait for a writer (review of PR #507).
#[cfg(unix)]
#[test]
fn a_usage_path_that_is_a_named_pipe_does_not_hang() {
    let dir = crate::preflight_tests::temp();
    let fifo = dir.join("usage.json");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success());
    let (tx, rx) = std::sync::mpsc::channel();
    let path = fifo.clone();
    std::thread::spawn(move || {
        let _ = tx.send(usage_json_readings(&path, &builtin(Tool::Grok), now()));
    });
    let read = rx.recv_timeout(Duration::from_secs(5));
    if read.is_err() {
        // Free the blocked open, so that the test process can end.
        let _ = std::fs::OpenOptions::new().write(true).open(&fifo);
    }
    assert_eq!(
        read.expect("the read of a named pipe hung"),
        Err("usage file is not a plain file".to_string())
    );
    // A folder is no usage file either.
    assert_eq!(
        usage_json_readings(&dir, &builtin(Tool::Grok), now()),
        Err("usage file is not a plain file".to_string())
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_usage_command_gives_the_json_and_fails_closed() {
    let table =
        toml::from_str::<UsageTable>("[grok]\ncommand = [\"grok-usage\", \"--json\"]\n").unwrap();
    assert_eq!(table.check(), Ok(()));
    let profile = table.profile(Tool::Grok);
    assert_eq!(source(&profile), "grok-usage");
    let iso = READER_OK.replace("December 8, 17:12", "2026-12-08T17:12:37Z");
    let output: &'static str = Box::leak(iso.into_boxed_str());
    let check = usage_check(&profile, None, now(), &canned(output));
    assert_eq!(check.outcome, Outcome::Ready(Level::Full));
    assert_eq!(check.detail, "Weekly limit 41% used");
    // The runner gets the argv and the timeout of the profile.
    let seen = |argv: &[String], limit: Duration| {
        assert_eq!(argv, ["grok-usage", "--json"]);
        assert_eq!(limit, Duration::from_secs(30));
        Err("grok-usage exit 3".to_string())
    };
    assert_eq!(
        wait_reason(&usage_check(&profile, None, now(), &seen).outcome),
        "usage unknown: usage command failed: grok-usage exit 3"
    );
    for (out, why) in [
        (READER_FAILED, "the usage reader failed (ok: false)"),
        ("", "usage file is not valid JSON"),
        ("screen busy", "usage file is not valid JSON"),
    ] {
        let out: &'static str = Box::leak(out.to_string().into_boxed_str());
        assert_eq!(
            wait_reason(&usage_check(&profile, None, now(), &canned(out)).outcome),
            format!("usage unknown: {why}")
        );
    }
    let big: &'static str = Box::leak(format!("{output}{}", " ".repeat(70_000)).into_boxed_str());
    assert_eq!(
        wait_reason(&usage_check(&profile, None, now(), &canned(big)).outcome),
        "usage unknown: usage command output is over 65536 bytes"
    );
    // unknown_action still decides when the user sets it.
    let review = Profile {
        unknown_action: UnknownAction::ReviewOnly,
        ..profile
    };
    let check = usage_check(&review, None, now(), &canned(""));
    assert_eq!(check.outcome, Outcome::Ready(Level::ReviewOnly));
}

#[test]
fn the_command_keys_of_config_toml_are_checked() {
    let table = |text: &str| toml::from_str::<UsageTable>(text).unwrap();
    for (bad, why) in [
        (
            "[codex]\ncommand = [\"codex\"]\n",
            "codex: format codex-sessions takes no command",
        ),
        (
            "[grok]\ncommand = [\"grok-usage\"]\npath = \"/srv/g.json\"\n",
            "grok: usage-json takes path or command, not both",
        ),
    ] {
        assert_eq!(table(bad).check(), Err(why.to_string()), "{bad}");
    }
    // A claude profile switched to usage-json does not run `claude -p /usage`
    // as the grok reader: with no command it reads the file.
    let moved = table("[claude]\nformat = \"usage-json\"\n").profile(Tool::Claude);
    assert!(moved.command.is_empty());
    assert_eq!(source(&moved), "usage file");
    let set = table("[claude]\nformat = \"usage-json\"\ncommand = [\"r\"]\n").profile(Tool::Claude);
    assert_eq!(set.command, ["r"]);
}
