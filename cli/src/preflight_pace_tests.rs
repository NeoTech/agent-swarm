//! Tests of the pace check of `coor preflight --tool` (NeoTech/agent-swarm#385): readings over, on, near and under the weekly pace line, no reset time, and the profile keys.

use crate::preflight::*;
use crate::preflight_pace::*;
use crate::preflight_tool::*;
use crate::preflight_usage::*;
use crate::preflight_usage_tests::{now, ts};

/// 84 h before the reset: half of the week is gone, the line is 50%.
const HALF: &str = "2026-12-07T08:00:00Z";
/// 120 h before the reset: 48 h of the week are gone, the line is 28.57%.
const DAY_TWO: &str = "2026-12-08T20:00:00Z";

fn week(used: f64, reset: Option<&str>) -> Reading {
    Reading {
        label: "Current week (all models)".into(),
        used,
        reset: reset.map(ts),
    }
}

fn paced(action: PaceAction) -> Profile {
    Profile {
        pace_margin: Some(10.0),
        pace_action: action,
        ..builtin(Tool::Claude)
    }
}

#[test]
fn the_pace_line_is_the_share_of_the_week_that_is_gone() {
    assert_eq!(pace_line(&week(0.0, Some(HALF)), now()), Some(50.0));
    let line = pace_line(&week(0.0, Some(DAY_TWO)), now()).unwrap();
    assert!((line - 100.0 * 48.0 / 168.0).abs() < 1e-9);
    // No reset, a reset in the past, a reset after more than 168 h: no line.
    assert_eq!(pace_line(&week(0.0, None), now()), None);
    assert_eq!(
        pace_line(&week(0.0, Some("2026-12-03T19:00:00Z")), now()),
        None
    );
    assert_eq!(
        pace_line(&week(0.0, Some("2026-12-10T20:00:01Z")), now()),
        None
    );
    // A limit that is not a week (the 5-hour session) has no pace.
    let session = Reading {
        label: "Current session".into(),
        ..week(0.0, Some("2026-12-03T21:00:00Z"))
    };
    assert_eq!(pace_line(&session, now()), None);
    // The agy weekly limit counts.
    let agy = Reading {
        label: "Gemini Models Weekly Limit Remaining".into(),
        ..week(0.0, Some(HALF))
    };
    assert_eq!(pace_line(&agy, now()), Some(50.0));
}

#[test]
fn over_the_line_gives_review_only_with_the_reason_in_the_detail() {
    let check = judge(
        &[week(58.0, Some(DAY_TWO))],
        &paced(PaceAction::ReviewOnly),
        now(),
    );
    assert_eq!(check.outcome, Outcome::Ready(Level::ReviewOnly));
    assert_eq!(
        check.detail,
        "Current week (all models) 58% used; pace: claude Current week (all models) 58% used, 28% of the week gone (margin 10)"
    );
}

#[test]
fn over_the_line_with_wait_gives_the_time_at_which_the_line_reaches_used_minus_margin() {
    // used 40, margin 10: the line reaches 30% at 50.4 h; now is 48 h: 8640 s.
    let check = judge(
        &[week(40.0, Some(DAY_TWO))],
        &paced(PaceAction::Wait),
        now(),
    );
    assert_eq!(
        check.outcome.line(),
        "WAIT pace: claude Current week (all models) 40% used, 28% of the week gone (margin 10) retry=8640"
    );
    // Far over the line: the retry is at most one day.
    let far = judge(
        &[week(90.0, Some(DAY_TWO))],
        &paced(PaceAction::Wait),
        now(),
    );
    assert!(matches!(
        far.outcome,
        Outcome::Wait {
            retry: Some(MAX_RETRY),
            ..
        }
    ));
}

#[test]
fn on_and_near_the_line_nothing_changes() {
    let review = paced(PaceAction::ReviewOnly);
    let wait = paced(PaceAction::Wait);
    let at = |used, profile: &Profile| judge(&[week(used, Some(HALF))], profile, now()).outcome;
    // The line is 50, the margin 10: 60 is on it, 60.1 is over it.
    assert_eq!(at(60.0, &review), Outcome::Ready(Level::Full));
    assert_eq!(at(60.0, &wait), Outcome::Ready(Level::Full));
    assert_eq!(at(60.1, &review), Outcome::Ready(Level::ReviewOnly));
    assert_eq!(
        at(60.1, &wait).line(),
        "WAIT pace: claude Current week (all models) 60.1% used, 50% of the week gone (margin 10) retry=605"
    );
}

#[test]
fn under_the_line_nothing_changes() {
    let profile = paced(PaceAction::Wait);
    let check = judge(&[week(20.0, Some(DAY_TWO))], &profile, now());
    assert_eq!(check.outcome, Outcome::Ready(Level::Full));
    assert_eq!(check.detail, "Current week (all models) 20% used");
    // The hard review limit still applies under the line.
    let late = "2026-12-03T21:00:00Z";
    assert_eq!(
        judge(&[week(88.0, Some(late))], &profile, now()).outcome,
        Outcome::Ready(Level::ReviewOnly)
    );
}

#[test]
fn with_no_reset_time_there_is_no_pace_check() {
    let profile = paced(PaceAction::Wait);
    assert_eq!(
        judge(&[week(80.0, None)], &profile, now()).outcome,
        Outcome::Ready(Level::Full)
    );
    assert_eq!(over_pace(&[week(80.0, None)], 0.0, now()), None);
}

#[test]
fn the_pace_check_is_off_by_default_and_the_hard_limits_win() {
    // No pace_margin: 80% on day two is READY full, as before.
    assert_eq!(builtin(Tool::Claude).pace_margin, None);
    assert_eq!(
        judge(&[week(80.0, Some(DAY_TWO))], &builtin(Tool::Claude), now()).outcome,
        Outcome::Ready(Level::Full)
    );
    // 96% is the usage WAIT with the reset, not the pace WAIT.
    let check = judge(
        &[week(96.0, Some(DAY_TWO))],
        &paced(PaceAction::Wait),
        now(),
    );
    assert_eq!(
        check.outcome.line(),
        "WAIT usage: claude via claude: Current week (all models) 96% used retry=86400"
    );
    // Of two limits over the line, the one furthest over is named.
    let model = Reading {
        label: "Current week (Fable)".into(),
        ..week(70.0, Some(DAY_TWO))
    };
    let check = judge(
        &[week(40.0, Some(DAY_TWO)), model],
        &paced(PaceAction::ReviewOnly),
        now(),
    );
    assert!(check
        .detail
        .ends_with("pace: claude Current week (Fable) 70% used, 28% of the week gone (margin 10)"));
}

#[test]
fn the_pace_keys_come_from_the_profile_and_are_checked() {
    let table = |text: &str| toml::from_str::<UsageTable>(text).unwrap();
    let set = table("[claude]\npace_margin = 10\npace_action = \"wait\"\n");
    assert_eq!(set.check(), Ok(()));
    let claude = set.profile(Tool::Claude);
    assert_eq!(
        (claude.pace_margin, claude.pace_action),
        (Some(10.0), PaceAction::Wait)
    );
    let margin_only = table("[agy]\npace_margin = 5\n").profile(Tool::Agy);
    assert_eq!(
        (margin_only.pace_margin, margin_only.pace_action),
        (Some(5.0), PaceAction::ReviewOnly)
    );
    for bad in [
        "[claude]\npace_margin = nan\n",
        "[claude]\npace_margin = -1\n",
        "[claude]\npace_margin = 101\n",
        "[claude]\npace_action = \"wait\"\n",
    ] {
        assert!(table(bad).check().is_err(), "{bad}");
    }
    assert!(toml::from_str::<UsageTable>("[claude]\npace_action = \"stop\"\n").is_err());
}
