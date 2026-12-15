//! Tests of the `used-lines` layouts of `coor preflight --tool` (NeoTech/agent-swarm#435): other labels, partly readable output, *usage unknown* and `unknown_action`. The layouts are constructed from the issue, not recorded.

use crate::preflight::{Level, Outcome};
use crate::preflight_checks::Check;
use crate::preflight_tool::*;
use crate::preflight_usage::usage_check_readings;
use crate::preflight_usage_tests::now;

fn check_with(profile: &Profile, text: &str) -> Check {
    let text = text.to_string();
    usage_check_readings(profile, None, now(), &move |_, _| Ok(text.clone())).0
}

fn check(text: &str) -> Check {
    check_with(&builtin(Tool::Claude), text)
}

const FULL: Outcome = Outcome::Ready(Level::Full);
const REVIEW: Outcome = Outcome::Ready(Level::ReviewOnly);

#[test]
fn a_layout_without_the_all_models_line_is_read() {
    for (text, outcome, detail) in [
        // Only weekly lines for each model.
        (
            "Current session: 13% used\nCurrent week (Opus): 3% used\nCurrent week (Fable): 88% used\n",
            REVIEW,
            "Current session 13% used, Current week (Opus) 3% used, Current week (Fable) 88% used",
        ),
        // A week line with no model group, in another case.
        ("Current Week: 40% used\n", FULL, "Current Week 40% used"),
        // Short labels.
        (
            "Session: 5% used · resets 3pm (UTC)\nWeekly limit: 86% used\n",
            REVIEW,
            "Session 5% used, Weekly limit 86% used",
        ),
    ] {
        let check = check(text);
        assert_eq!((check.outcome, check.detail.as_str()), (outcome, detail));
    }
    // The wait limit and the reset time work in each layout.
    assert_eq!(
        check("Current week (Opus): 96% used · resets Dec 3, 1pm (America/Los_Angeles)\n")
            .outcome
            .line(),
        "WAIT usage: claude via claude: Current week (Opus) 96% used retry=3600"
    );
}

#[test]
fn an_unknown_layout_continues_and_says_usage_unknown() {
    for text in ["", "Usage is not available\n", "Plan: Team\nCost: $3\n"] {
        let check = check(text);
        assert_eq!(check.outcome, FULL, "{text:?}");
        assert_eq!(check.detail, "usage unknown: no used percent line");
    }
    let week = check("Current session: 13% used\n");
    assert_eq!(week.outcome, FULL);
    assert_eq!(
        week.detail,
        "Current session 13% used; usage unknown: no week line"
    );
    let bad = check("Current session: lots\nCurrent week (all models): 3% used\n");
    assert_eq!(bad.outcome, FULL);
    assert_eq!(
        bad.detail,
        "Current week (all models) 3% used; usage unknown: no used percent for 'Current session'"
    );
}

#[test]
fn a_full_limit_waits_also_when_another_part_is_unknown() {
    for (text, label) in [
        ("Current session: 99% used\n", "Current session 99%"),
        // The unreadable line comes first and must not hide the full one.
        (
            "Current session: lots\nCurrent week (Opus): 97% used\n",
            "Current week (Opus) 97%",
        ),
        // Over the limit is a full limit.
        (
            "Current session: 130% used\nCurrent week (all models): 3% used\n",
            "Current session 100%",
        ),
    ] {
        assert_eq!(
            check(text).outcome.line(),
            format!("WAIT usage: claude via claude: {label} used retry=600")
        );
    }
}

#[test]
fn unknown_action_sets_the_result_of_an_unknown_layout() {
    let profile = |action: &str| {
        let text = format!("[claude]\nunknown_action = \"{action}\"\nretry = 120\n");
        let table: UsageTable = toml::from_str(&text).unwrap();
        assert_eq!(table.check(), Ok(()));
        table.profile(Tool::Claude)
    };
    assert_eq!(builtin(Tool::Claude).unknown_action, UnknownAction::Full);
    for (action, line) in [
        ("full", "READY full"),
        ("review-only", "READY review-only"),
        ("wait", "WAIT usage unknown: no used percent line retry=120"),
    ] {
        let outcome = check_with(&profile(action), "no usage here\n").outcome;
        assert_eq!(outcome.line(), line);
    }
    // A known layout does not use the action; a full limit keeps its own reason.
    let wait = profile("wait");
    assert_eq!(check_with(&wait, "Current week: 3% used\n").outcome, FULL);
    assert_eq!(
        check_with(&wait, "Current session: 99% used\n")
            .outcome
            .line(),
        "WAIT usage: claude via claude: Current session 99% used retry=120"
    );
    // A bad word and a format that has no unknown layout are refused.
    assert!(toml::from_str::<UsageTable>("[claude]\nunknown_action = \"go\"\n").is_err());
    let agy: UsageTable = toml::from_str("[agy]\nunknown_action = \"full\"\n").unwrap();
    assert_eq!(
        agy.check(),
        Err("agy: unknown_action needs format used-lines, codex-sessions or usage-json".into())
    );
}

#[test]
fn a_required_label_of_the_operator_still_waits() {
    let strict = Profile {
        required: vec!["Current week (all models)".into()],
        ..builtin(Tool::Claude)
    };
    assert_eq!(
        check_with(&strict, "Current week (Opus): 3% used\n")
            .outcome
            .line(),
        "WAIT usage: no match for 'Current week (all models)' retry=600"
    );
}

#[test]
fn the_readings_of_another_layout_go_to_the_host_windows() {
    use crate::usage_windows::windows_of;
    let text = "Session: 5% used\nWeekly limit: 40% used\nWeekly (Opus): 7% used\n";
    let (_, readings) =
        usage_check_readings(&builtin(Tool::Claude), None, now(), &|_, _| Ok(text.into()));
    let windows: Vec<(String, Option<String>, Option<f64>)> =
        windows_of(Tool::Claude, &readings, now())
            .into_iter()
            .map(|w| (w.window, w.model, w.percent))
            .collect();
    assert_eq!(
        windows,
        [
            ("session_5h".into(), None, Some(5.0)),
            ("week".into(), None, Some(40.0)),
            ("week_model".into(), Some("opus".into()), Some(7.0)),
        ]
    );
}
