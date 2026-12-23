//! Tests of the record step of the loop (#623): the public reason, the owed releases of the released keys, and one time limit for all.

use std::time::{Duration, Instant};

use super::*;
use crate::agent::record_release::tests::{comment, record, Fake};

#[test]
fn the_reason_is_a_fixed_text_with_no_path_or_pause_text() {
    let pause = "the PAUSE file: pacer: hour budget used (/home/x/agents/w1/PAUSE)";
    let why = reason(Some(pause), "at the pause");
    assert_eq!(
        why,
        "the PAUSE file of the agent, for example a budget stop"
    );
    assert_eq!(
        reason(Some("the STOP file /x/STOP"), "at the pause"),
        "the STOP file of the agent"
    );
    assert_eq!(
        reason(Some("HOLD from coordinator"), "after the session"),
        "a HOLD"
    );
    assert_eq!(reason(None, "after the session"), "session ended");
    assert_eq!(reason(None, "at the end of the loop"), "the loop ended");
}

#[test]
fn the_released_keys_owe_one_release_for_each_thread() {
    let keys: Vec<String> = [
        "issue:7",
        "file:pr/7",
        "review",
        "file:CHANGELOG.md",
        "issue:9",
    ]
    .iter()
    .map(|k| k.to_string())
    .collect();
    let owed = owed_for(&keys, "session ended", "w1", "a/b");
    let numbers: Vec<u64> = owed.iter().map(|o| o.number).collect();
    assert_eq!(numbers, [7, 9]);
    assert_eq!(owed[0].key, "issue:7");
}

#[test]
fn two_stops_on_one_thread_stay_two_entries_with_their_stop_times() {
    let owed = owed_for(&["issue:7".to_string()], "session ended", "w1", "a/b");
    let mut all = Vec::new();
    keep(&mut all, owed.clone(), "2026-12-23T13:00:00Z");
    keep(&mut all, owed.clone(), "2026-12-23T13:00:00Z");
    assert_eq!(all.len(), 1, "the same entry is kept one time");
    keep(&mut all, owed, "2026-12-23T14:00:00Z");
    let times: Vec<_> = all.iter().filter_map(|o| o.stopped.as_deref()).collect();
    assert_eq!(times, ["2026-12-23T13:00:00Z", "2026-12-23T14:00:00Z"]);
}

#[test]
fn a_failed_login_read_keeps_each_release_and_posts_nothing() {
    let fake = Fake::new(vec![comment(1, "bot", &record("reviewer", "bot / w1"))]);
    let gh = |args: &[String], left: Duration| {
        if args.first().map(String::as_str) == Some("api")
            && args.get(1).map(String::as_str) == Some("user")
        {
            return Err(CoorError::Transport("gh: not logged in".into()));
        }
        fake.gh(args, left)
    };
    let ctx = Ctx {
        gh: &gh,
        repo: "a/b",
        me: "w1",
        deadline: Instant::now() + rr::BUDGET,
    };
    let keys = vec!["issue:7".to_string(), "issue:8".to_string()];
    let failed = settle(&ctx, owed_for(&keys, "session ended", "w1", "a/b"));
    assert_eq!(failed.len(), 2);
    assert!(fake.calls.borrow().is_empty());
}

#[test]
fn no_released_key_makes_no_call() {
    let gh = |_: &[String], _: Duration| -> Result<String, CoorError> {
        Err(CoorError::Transport("no call is expected".into()))
    };
    let ctx = Ctx {
        gh: &gh,
        repo: "a/b",
        me: "w1",
        deadline: Instant::now() + rr::BUDGET,
    };
    assert!(settle(
        &ctx,
        owed_for(&["review".to_string()], "session ended", "w1", "a/b")
    )
    .is_empty());
}

#[test]
fn the_time_limit_is_a_few_seconds_for_all_threads() {
    assert!(rr::BUDGET <= Duration::from_secs(10));
    let fake = Fake::new(vec![comment(1, "bot", &record("reviewer", "bot / w1"))]);
    let slow = |args: &[String], left: Duration| {
        std::thread::sleep(Duration::from_millis(300));
        fake.gh(args, left)
    };
    let ctx = Ctx {
        gh: &slow,
        repo: "a/b",
        me: "w1",
        deadline: Instant::now() + Duration::from_millis(1200),
    };
    let keys: Vec<String> = (1..=20).map(|n| format!("issue:{n}")).collect();
    let start = Instant::now();
    let failed = settle(&ctx, owed_for(&keys, "session ended", "w1", "a/b"));
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    assert!(
        !failed.is_empty(),
        "the threads after the limit are kept for the retry"
    );
}

/// The settings of the agent folder can change between the stop and the
/// retry: the entry of w1 never releases the record of w2 (PR #624).
#[test]
fn a_retry_with_a_changed_agent_repo_or_login_posts_nothing() {
    for (me, repo, login) in [
        ("w2", "a/b", "bot"),
        ("w1", "a/c", "bot"),
        ("w1", "a/b", "kim"),
    ] {
        let theirs = record("reviewer", &format!("{login} / {me}"));
        let fake = Fake::new(vec![comment(1, login, &theirs)]);
        let gh = |args: &[String], left: Duration| fake.gh(args, left);
        let mut owed = owed_for(&["issue:7".to_string()], "session ended", "w1", "a/b");
        owed[0].stopped = Some("2026-12-23T13:05:00Z".into());
        owed[0].login = Some("bot".into());
        let ctx = Ctx {
            gh: &gh,
            repo,
            me,
            deadline: Instant::now() + rr::BUDGET,
        };
        let result = ctx.release(login, &mut owed[0]);
        assert_eq!(fake.posts(), 0, "{me} {repo} {login}");
        assert!(result.is_err(), "{me} {repo} {login}");
    }
}
