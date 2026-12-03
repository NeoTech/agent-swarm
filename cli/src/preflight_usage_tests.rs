//! Tests of `coor preflight --tool` (NeoTech/agent-swarm#286): tool choice, the built-in profiles, the parse of recorded usage output, the limits and each fail-closed case.

use std::time::{Duration, Instant};

use jiff::Timestamp;

use crate::error::CoorError;
use crate::preflight::*;
use crate::preflight_tests::{temp, wait_reason};
use crate::preflight_tool::*;
use crate::preflight_usage::*;

/// `claude -p /usage` output in the form that the issue records.
const CLAUDE_SAMPLE: &str = "\
Current session: 13% used · resets Dec 3, 3:10pm (America/Los_Angeles)
Current week (all models): 3% used · resets Dec 10, 9am (America/Los_Angeles)
Current week (Sonnet only): 1% used · resets Dec 10, 9am (America/Los_Angeles)
";

/// `agy usage` output: tab-separated, the percent is the remaining part.
const AGY_SAMPLE: &str = "\
Gemini Models\tFive Hour Limit Remaining\t90%\t2026-12-03T22:00:00Z
Gemini Models\tWeekly Limit Remaining\t72%\t2026-12-08T17:12:37Z
Claude and GPT models\tFive Hour Limit Remaining\t10%\t2026-12-03T21:00:00Z
Claude and GPT models\tWeekly Limit Remaining\tdisabled
";

/// 2026-12-03 12:00 in Los Angeles.
fn now() -> Timestamp {
    "2026-12-03T20:00:00Z".parse().unwrap()
}

fn ts(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn canned(output: &'static str) -> impl Fn(&[String], Duration) -> Result<String, String> {
    move |_: &[String], _: Duration| Ok(output.to_string())
}

#[test]
fn the_claude_sample_parses_with_the_reset_times() {
    let limits = builtin(Tool::Claude).limits;
    let readings = parse_used_lines(CLAUDE_SAMPLE, &limits, now()).unwrap();
    assert_eq!(
        readings,
        [
            Reading {
                label: "Current session".into(),
                used: 13.0,
                reset: Some(ts("2026-12-03T23:10:00Z")),
            },
            Reading {
                label: "Current week (all models)".into(),
                used: 3.0,
                reset: Some(ts("2026-12-10T17:00:00Z")),
            },
        ]
    );
    let check = usage_check(&builtin(Tool::Claude), None, now(), &canned(CLAUDE_SAMPLE));
    assert_eq!(check.outcome, Outcome::Ready(Level::Full));
    assert_eq!(
        check.detail,
        "Current session 13% used, Current week (all models) 3% used"
    );
}

#[test]
fn claude_reset_times_parse_in_their_time_zone() {
    // A time only: the next such time.
    assert_eq!(
        parse_claude_reset(" 3:10pm (America/Los_Angeles)", now()),
        Some(ts("2026-12-03T23:10:00Z"))
    );
    assert_eq!(
        parse_claude_reset("9am (America/Los_Angeles)", now()),
        Some(ts("2026-12-04T17:00:00Z"))
    );
    assert_eq!(
        parse_claude_reset("12am (UTC)", now()),
        Some(ts("2026-12-04T00:00:00Z"))
    );
    // A date more than 30 days back is in the next year.
    assert_eq!(
        parse_claude_reset("Jan 2, 10am (UTC)", now()),
        Some(ts("2027-01-02T10:00:00Z"))
    );
    assert_eq!(
        parse_claude_reset("Dec 10 at 9:30am (UTC)", now()),
        Some(ts("2026-12-10T09:30:00Z"))
    );
    for bad in [
        "soon",
        "Dec 3, 15:10 (UTC)",
        "Dec 3, 3:10pm (Nowhere/City)",
        "Dec 33, 3pm (UTC)",
        "13pm (UTC)",
    ] {
        assert_eq!(parse_claude_reset(bad, now()), None, "{bad}");
    }
}

#[test]
fn the_agy_sample_parses_and_the_model_picks_the_pool() {
    let profile = builtin(Tool::Agy);
    let all = pick_pools(&profile, None).unwrap();
    assert_eq!(all, ["Claude and GPT models", "Gemini Models"]);
    let readings = parse_remaining_tabs(AGY_SAMPLE, &profile.limits, &all).unwrap();
    // `disabled` does not apply; the percent is remaining, so 10% remaining is 90% used.
    let used: Vec<(String, f64)> = readings.iter().map(|r| (r.label.clone(), r.used)).collect();
    assert_eq!(
        used,
        [
            (
                "Claude and GPT models Five Hour Limit Remaining".into(),
                90.0
            ),
            ("Gemini Models Five Hour Limit Remaining".into(), 10.0),
            ("Gemini Models Weekly Limit Remaining".into(), 28.0),
        ]
    );
    assert_eq!(readings[2].reset, Some(ts("2026-12-08T17:12:37Z")));
    // Without a model each pool counts: the Claude pool at 90% gives review-only.
    let agy = |model| usage_check(&profile, model, now(), &canned(AGY_SAMPLE)).outcome;
    assert_eq!(agy(None), Outcome::Ready(Level::ReviewOnly));
    assert_eq!(agy(Some("gemini-3-pro")), Outcome::Ready(Level::Full));
    assert_eq!(
        agy(Some("Claude-Opus-4")),
        Outcome::Ready(Level::ReviewOnly)
    );
    assert_eq!(
        agy(Some("mystery-1")).line(),
        "WAIT usage: no pool for model mystery-1 retry=600"
    );
    // A pool with each limit disabled, a missing row and a bad value fail closed.
    let off = "Gemini Models\tFive Hour Limit Remaining\tdisabled\nGemini Models\tWeekly Limit Remaining\tdisabled\n";
    let gemini = ["Gemini Models".to_string()];
    assert_eq!(
        parse_remaining_tabs(off, &profile.limits, &gemini),
        Err("each limit of 'Gemini Models' is disabled".into())
    );
    assert!(parse_remaining_tabs(
        "Gemini Models\tWeekly Limit Remaining\t50%\n",
        &profile.limits,
        &gemini
    )
    .is_err());
    let bad = "Gemini Models\tFive Hour Limit Remaining\tmany\nGemini Models\tWeekly Limit Remaining\t50%\n";
    assert!(parse_remaining_tabs(bad, &profile.limits, &gemini).is_err());
}

#[test]
fn the_used_percent_gives_full_review_only_or_wait_with_the_reset() {
    let profile = builtin(Tool::Claude);
    let reading = |used, reset: Option<&str>| Reading {
        label: "Current session".into(),
        used,
        reset: reset.map(ts),
    };
    let soon = Some("2026-12-03T21:00:00Z");
    let level = |used| judge(&[reading(used, soon)], &profile, now()).outcome;
    assert_eq!(level(84.9), Outcome::Ready(Level::Full));
    assert_eq!(level(85.0), Outcome::Ready(Level::ReviewOnly));
    assert_eq!(level(94.9), Outcome::Ready(Level::ReviewOnly));
    assert_eq!(
        level(95.0).line(),
        "WAIT usage: Current session 95% used retry=3600"
    );
    // No reset, or a reset in the past: 600 s. A reset after one day: one day.
    assert_eq!(
        judge(&[reading(99.0, None)], &profile, now())
            .outcome
            .line(),
        "WAIT usage: Current session 99% used retry=600"
    );
    let past = Some("2026-12-03T19:00:00Z");
    assert_eq!(
        judge(&[reading(99.0, past)], &profile, now())
            .outcome
            .line(),
        "WAIT usage: Current session 99% used retry=600"
    );
    let week = Some("2026-12-10T17:00:00Z");
    assert_eq!(
        judge(&[reading(100.0, week)], &profile, now())
            .outcome
            .line(),
        "WAIT usage: Current session 100% used retry=86400"
    );
    // Two full limits: the later reset gives the retry.
    let both = [
        reading(96.0, soon),
        Reading {
            label: "Current week (all models)".into(),
            ..reading(97.0, Some("2026-12-03T22:00:00Z"))
        },
    ];
    assert_eq!(
        judge(&both, &profile, now()).outcome.line(),
        "WAIT usage: Current week (all models) 97% used retry=7200"
    );
    // The limits come from the profile.
    let strict = Profile {
        review_percent: 10.0,
        wait_percent: 50.0,
        ..profile.clone()
    };
    assert_eq!(
        usage_check(&strict, None, now(), &canned(CLAUDE_SAMPLE)).outcome,
        Outcome::Ready(Level::ReviewOnly)
    );
}

#[test]
fn each_failure_of_the_usage_command_is_a_wait() {
    let profile = builtin(Tool::Claude);
    let fails =
        |why: &'static str| move |_: &[String], _: Duration| Err::<String, String>(why.into());
    for (why, line) in [
        (
            "claude timeout after 30 s",
            "WAIT usage: claude timeout after 30 s retry=600",
        ),
        ("claude exit 1", "WAIT usage: claude exit 1 retry=600"),
        (
            "cannot start claude",
            "WAIT usage: cannot start claude retry=600",
        ),
    ] {
        assert_eq!(
            usage_check(&profile, None, now(), &fails(why))
                .outcome
                .line(),
            line
        );
    }
    for (output, line) in [
        ("", "WAIT usage: no match for 'Current session' retry=600"),
        (
            "Current session: 13% used\n",
            "WAIT usage: no match for 'Current week (all models)' retry=600",
        ),
        (
            "Current session: lots\nCurrent week (all models): 3% used\n",
            "WAIT usage: no used percent for 'Current session' retry=600",
        ),
        (
            "Current session: 130% used\nCurrent week (all models): 3% used\n",
            "WAIT usage: no used percent for 'Current session' retry=600",
        ),
    ] {
        let check = usage_check(&profile, None, now(), &move |_: &[String], _: Duration| {
            Ok(output.to_string())
        });
        assert_eq!(check.outcome.line(), line, "{output:?}");
    }
    // The command gets the argv and the time limit of the profile.
    let seen = std::cell::RefCell::new(None);
    let record = |argv: &[String], limit: Duration| {
        *seen.borrow_mut() = Some((argv.join(" "), limit));
        Ok(CLAUDE_SAMPLE.to_string())
    };
    usage_check(&profile, None, now(), &record);
    assert_eq!(
        *seen.borrow(),
        Some(("claude -p /usage".into(), Duration::from_secs(30)))
    );
}

/// A command that prints `line`, with no shell script file.
fn echo(line: &str) -> Vec<String> {
    if cfg!(windows) {
        ["cmd", "/C", &format!("echo {line}")]
            .map(String::from)
            .to_vec()
    } else {
        ["sh", "-c", &format!("echo '{line}'")]
            .map(String::from)
            .to_vec()
    }
}

#[test]
fn the_real_command_runs_as_argv_with_its_time_limit() {
    let limit = Duration::from_secs(20);
    assert_eq!(
        run_command(&echo("Current session: 5% used"), limit).map(|s| s.trim().to_string()),
        Ok("Current session: 5% used".into())
    );
    assert_eq!(run_command(&[], limit), Err("no usage command".into()));
    assert_eq!(
        run_command(&["coor-no-such-program-286".into()], limit),
        Err("cannot start coor-no-such-program-286".into())
    );
    let exit: Vec<String> = if cfg!(windows) {
        vec!["cmd".into(), "/C".into(), "exit 3".into()]
    } else {
        vec!["sh".into(), "-c".into(), "exit 3".into()]
    };
    assert!(run_command(&exit, limit).unwrap_err().ends_with(" exit 3"));
    let hang: Vec<String> = if cfg!(windows) {
        vec!["ping".into(), "-n".into(), "30".into(), "127.0.0.1".into()]
    } else {
        vec!["sleep".into(), "30".into()]
    };
    let started = Instant::now();
    let err = run_command(&hang, Duration::from_secs(1)).unwrap_err();
    assert!(err.ends_with("timeout after 1 s"), "{err}");
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "{:?}",
        started.elapsed()
    );
}

#[cfg(unix)]
#[test]
fn the_timeout_also_kills_a_child_of_the_usage_command() {
    let dir = temp();
    let mark = dir.join("child-ran");
    let script = format!("(sleep 2; touch '{}') & sleep 30", mark.display());
    let err = run_command(
        &["sh".into(), "-c".into(), script],
        Duration::from_millis(300),
    )
    .unwrap_err();
    assert_eq!(err, "sh timeout after 0 s");
    std::thread::sleep(Duration::from_secs(3));
    assert!(
        !mark.exists(),
        "the child of the usage command still ran after the timeout"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn run_gives_the_exit_code_of_the_tool_usage() {
    let home = temp();
    let open =
        "[preflight]\nmin_disk_gb = 0\nmax_load = 1e9\nmin_memory_mb = 0\nmax_swap_percent = 100\n";
    let config = |line: &str| {
        // A JSON array of plain strings is a TOML array too.
        let command = serde_json::to_string(&echo(line)).unwrap();
        let text = format!("{open}\n[preflight.usage.claude]\ncommand = {command}\nlimits = [\"Current session\"]\n");
        std::fs::write(home.join("config.toml"), text).unwrap();
    };
    let args = |extra: &[&str]| -> Vec<String> {
        let mut args = vec![
            "--no-report".to_string(),
            "--home".into(),
            home.display().to_string(),
        ];
        args.extend(extra.iter().map(|s| s.to_string()));
        args
    };
    let none = |_: &str| None;
    let claude_code = |key: &str| (key == "CLAUDECODE").then(|| "1".to_string());
    for (line, code) in [
        ("Current session: 10% used", EXIT_READY_FULL),
        ("Current session: 90% used", EXIT_READY_REVIEW),
        ("Current session: 99% used", EXIT_WAIT),
        ("no usage here", EXIT_WAIT),
    ] {
        config(line);
        assert_eq!(run(&args(&[]), &none).unwrap(), code, "{line}");
    }
    config("Current session: 10% used");
    assert_eq!(
        run(&args(&["--tool", "claude"]), &claude_code).unwrap(),
        EXIT_READY_FULL
    );
    // A contradicting --tool waits; a skipped tool is not checked.
    assert_eq!(
        run(&args(&["--tool", "codex"]), &claude_code).unwrap(),
        EXIT_WAIT
    );
    assert_eq!(
        run(&args(&["--tool=grok"]), &none).unwrap(),
        EXIT_READY_FULL
    );
    for bad in [
        &["--tool", "gemini"][..],
        &["--tool"],
        &["--model"],
        &["extra"],
        &["--bogus"],
    ] {
        assert!(
            matches!(run(&args(bad), &none), Err(CoorError::Usage(_))),
            "{bad:?}"
        );
    }
    let wait = Outcome::wait("tool mismatch: x", None);
    assert_eq!(wait_reason(&wait), "tool mismatch: x");
    std::fs::remove_dir_all(home).unwrap();
}
