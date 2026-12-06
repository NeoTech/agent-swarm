//! Tests of the usage parse of `coor preflight --tool` (NeoTech/agent-swarm#286) with the output of the real claude and agy CLIs, recorded on a host on 2026-12-03; format in docs/protocol.md, section 25.

use jiff::Timestamp;

use crate::preflight::*;
use crate::preflight_tool::*;
use crate::preflight_usage::*;
use crate::preflight_usage_tests::{canned, now, ts};

/// Real `claude -p /usage` of a login with no active 5-hour window: no
/// `Current session` line, the reset has the `<month> <day> at <hour>` form.
const CLAUDE_NO_SESSION: &str = "\
Current week (all models): 61% used · resets Dec 6 at 10am (America/Los_Angeles)
Current week (Fable): 28% used · resets Dec 6 at 10am (America/Los_Angeles)
";

/// Real `claude -p /usage` of a login with an active 5-hour window: the
/// reset has the `<month> <day>, <hour>:<minute>` form.
const CLAUDE_SESSION: &str = "\
Current session: 13% used · resets Dec 3, 3:10pm (America/Los_Angeles)
Current week (all models): 3% used · resets Dec 10, 9am (America/Los_Angeles)
";

/// Real `agy usage` output. The host record elided two reset times; this
/// fixture fills them in. The `disabled` row ends with a tab.
const AGY_REAL: &str = "\
Gemini Models\tWeekly Limit Remaining\t71%\t2026-12-08T17:12:37Z
Gemini Models\tFive Hour Limit Remaining\t92%\t2026-12-03T23:00:00Z
Claude and GPT models\tWeekly Limit Remaining\t0%\t2026-12-08T17:12:37Z
Claude and GPT models\tFive Hour Limit Remaining\tdisabled\t
";

#[test]
fn real_claude_output_without_a_session_line_is_ready() {
    let profile = builtin(Tool::Claude);
    let readings =
        parse_used_lines(CLAUDE_NO_SESSION, &profile.limits, &profile.required, now()).unwrap();
    let six_dec = Some(ts("2026-12-06T18:00:00Z"));
    assert_eq!(
        readings,
        [
            Reading {
                label: "Current week (all models)".into(),
                used: 61.0,
                reset: six_dec,
            },
            Reading {
                label: "Current week (Fable)".into(),
                used: 28.0,
                reset: six_dec,
            },
        ]
    );
    let check = usage_check(&profile, None, now(), &canned(CLAUDE_NO_SESSION));
    assert_eq!(check.outcome, Outcome::Ready(Level::Full));
    assert_eq!(
        check.detail,
        "Current week (all models) 61% used, Current week (Fable) 28% used"
    );
}

#[test]
fn real_claude_output_with_a_session_line_is_ready() {
    let profile = builtin(Tool::Claude);
    let readings =
        parse_used_lines(CLAUDE_SESSION, &profile.limits, &profile.required, now()).unwrap();
    let resets: Vec<Option<Timestamp>> = readings.iter().map(|r| r.reset).collect();
    assert_eq!(
        resets,
        [
            Some(ts("2026-12-03T23:10:00Z")),
            Some(ts("2026-12-10T17:00:00Z"))
        ]
    );
    let check = usage_check(&profile, None, now(), &canned(CLAUDE_SESSION));
    assert_eq!(check.outcome, Outcome::Ready(Level::Full));
}

#[test]
fn the_worst_claude_line_decides_and_no_line_waits() {
    let profile = builtin(Tool::Claude);
    let line = |text: &'static str| {
        usage_check(&profile, None, now(), &canned(text))
            .outcome
            .line()
    };
    // A model week line alone can make the login wait.
    assert_eq!(
        line(
            "Current week (all models): 40% used · resets Dec 6 at 10am (America/Los_Angeles)\n\
             Current week (Fable): 97% used · resets Dec 4 at 10am (America/Los_Angeles)\n"
        ),
        "WAIT usage: claude via claude -p /usage: Current week (Fable) 97% used retry=79200"
    );
    assert_eq!(
        line("Current session: 88% used · resets 3pm (UTC)\nCurrent week (all models): 3% used\n"),
        "READY review-only"
    );
    // No week line of all models, or a matched line without a percent: WAIT.
    assert_eq!(
        line("Usage is not available\n"),
        "WAIT usage: no match for 'Current week (all models)' retry=600"
    );
    assert_eq!(
        line("Current session: unknown\nCurrent week (all models): 3% used\n"),
        "WAIT usage: no used percent for 'Current session' retry=600"
    );
    // A profile with no required label still waits on no used-percent line.
    let loose = Profile {
        required: Vec::new(),
        ..profile.clone()
    };
    assert_eq!(
        usage_check(&loose, None, now(), &canned("Usage is not available\n"))
            .outcome
            .line(),
        "WAIT usage: no used percent line for 'Current session' or 'Current week' retry=600"
    );
}

#[test]
fn real_agy_output_uses_the_gemini_pool_without_a_model() {
    let profile = builtin(Tool::Agy);
    let check = |model| usage_check(&profile, model, now(), &canned(AGY_REAL));
    // Without --model the empty Claude and GPT pool does not stop a Gemini agent.
    let default = check(None);
    assert_eq!(default.outcome, Outcome::Ready(Level::Full));
    assert_eq!(
        default.detail,
        "Gemini Models Five Hour Limit Remaining 8% used, \
         Gemini Models Weekly Limit Remaining 29% used; \
         default pool Gemini Models, give --model to pick the pool"
    );
    assert_eq!(
        check(Some("gemini-3-pro")).outcome,
        Outcome::Ready(Level::Full)
    );
    assert_eq!(
        check(Some("claude-opus-4")).outcome.line(),
        "WAIT usage: agy via agy usage: Claude and GPT models Weekly Limit Remaining 100% used retry=86400"
    );
}

/// `agy usage` output: tab-separated, the percent is the remaining part.
const AGY_SAMPLE: &str = "\
Gemini Models\tFive Hour Limit Remaining\t90%\t2026-12-03T22:00:00Z
Gemini Models\tWeekly Limit Remaining\t72%\t2026-12-08T17:12:37Z
Claude and GPT models\tFive Hour Limit Remaining\t10%\t2026-12-03T21:00:00Z
Claude and GPT models\tWeekly Limit Remaining\tdisabled
";

#[test]
fn the_agy_sample_parses_and_the_model_picks_the_pool() {
    let profile = builtin(Tool::Agy);
    // Without a model: the Gemini pool (the agy default). A profile without
    // a default pool checks each pool.
    assert_eq!(pick_pools(&profile, None).unwrap(), ["Gemini Models"]);
    let each = Profile {
        default_pool: None,
        ..profile.clone()
    };
    let all = pick_pools(&each, None).unwrap();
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
    // Without a model only the Gemini pool counts; without a default pool
    // each pool counts and the Claude pool at 90% gives review-only.
    let agy = |model| usage_check(&profile, model, now(), &canned(AGY_SAMPLE)).outcome;
    assert_eq!(agy(None), Outcome::Ready(Level::Full));
    assert_eq!(
        usage_check(&each, None, now(), &canned(AGY_SAMPLE)).outcome,
        Outcome::Ready(Level::ReviewOnly)
    );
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
