//! Tests of the retry and authorship rules of #623: a retry covers only the records of its stop, a second agent on the login gives no head and no result, and a failed PR head read is a failure.

use super::tests::{comment, on_issue, owed, record, run, run_owed, Fake};
use super::*;

const OTHER_HEAD: &str = "ffffffffffffffffffffffffffffffffffffffff";

fn last_body(fake: &Fake) -> String {
    let thread = fake.thread.borrow();
    thread.last().expect("a comment").body.clone()
}

#[test]
fn a_retry_after_a_lost_answer_never_releases_a_newer_record() {
    let fake = Fake::new(vec![comment(1, "bot", &record("reviewer", "bot / w1"))]);
    fake.post_mode.set(2);
    let mut item = owed();
    assert!(run_owed(&fake, &mut item).is_err());
    fake.post_mode.set(0);
    let newer = comment(200, "bot", &record("reviewer", "bot / w1"));
    fake.thread.borrow_mut().push(newer);
    // The entry goes through the file between the two tries.
    let text = serde_json::to_string(&item).expect("text");
    let mut item: Owed = serde_json::from_str(&text).expect("entry");
    assert!(run_owed(&fake, &mut item).expect("read").is_empty());
    assert_eq!(fake.posts(), 1, "the newer record stays active");
}

#[test]
fn a_retry_with_no_first_read_releases_only_records_from_before_the_stop() {
    // The comments are of 13:01 and 13:09; the stop was at 13:05.
    let fake = Fake::new(vec![
        comment(1, "bot", &record("reviewer", "bot / w1")),
        comment(9, "bot", &record("reviewer", "bot / w1")),
    ]);
    let mut item = owed();
    item.stopped = Some("2026-12-23T13:05:00Z".into());
    let posted = run_owed(&fake, &mut item).expect("posted");
    assert_eq!(posted, ["https://github.com/a/b/pull/7#issuecomment-1"]);
}

/// The times of GitHub have whole seconds: a record of the second of the
/// stop can be older or newer, so a person must look at it.
#[test]
fn a_record_of_the_same_second_as_the_stop_is_left_for_a_person() {
    let fake = Fake::new(vec![
        comment(1, "bot", &record("reviewer", "bot / w1")),
        comment(5, "bot", &record("reviewer", "bot / w1")),
    ]);
    let mut item = owed();
    item.stopped = Some("2026-12-23T13:05:00Z".into());
    let result = run_owed(&fake, &mut item);
    assert_eq!(fake.posts(), 1, "only the older record is released");
    assert!(last_body(&fake).contains("issuecomment-1\n"));
    let err = result.expect_err("a person must look");
    assert!(err.to_string().contains("issuecomment-5"), "{err}");
}

#[test]
fn a_second_agent_on_the_login_gives_no_head_and_no_result() {
    for by in [
        "Agent: w2 · Codex",
        "Agent: w2 (covering w1)",
        "Owner: bot / session w1 / w2",
        "Owner: bot / w2 (for bot / w1 )",
    ] {
        let other = format!("{by}\nPublished head: {OTHER_HEAD}");
        let fake = Fake::new(vec![
            comment(1, "bot", &record("reviewer", "bot / w1")),
            comment(2, "bot", &other),
        ]);
        on_issue(&fake);
        run(&fake).expect("posted");
        let text = last_body(&fake);
        assert!(!text.contains(OTHER_HEAD), "{text}");
        assert!(text.contains("Final head: 0123456789abcdef"), "{text}");
        assert!(text.contains("no verdict was posted"), "{text}");
    }
}

#[test]
fn a_comment_with_the_name_of_this_agent_can_hold_the_result() {
    let own = format!("Verdict: good\nPublished head: {OTHER_HEAD}\n\nAgent: w1 (review)");
    let fake = Fake::new(vec![
        comment(1, "bot", &record("reviewer", "bot / w1")),
        comment(2, "bot", &own),
    ]);
    on_issue(&fake);
    run(&fake).expect("posted");
    let text = last_body(&fake);
    assert!(
        text.contains(&format!("Final head: {OTHER_HEAD}")),
        "{text}"
    );
    assert!(text.contains("a later comment of this agent"), "{text}");
}

#[test]
fn a_comment_that_names_no_agent_makes_the_head_and_the_result_unclear() {
    // `Codex` is not a valid agent id.
    for by in ["", "Agent: Codex for w1\n"] {
        let fake = Fake::new(vec![
            comment(1, "bot", &record("reviewer", "bot / w1")),
            comment(2, "bot", &format!("{by}Published head: {OTHER_HEAD}")),
        ]);
        on_issue(&fake);
        run(&fake).expect("posted");
        let text = last_body(&fake);
        assert!(text.contains("Final head: unknown"), "{text}");
        assert!(text.contains("a later comment names no agent"), "{text}");
        assert!(!text.contains("no verdict was posted"), "{text}");
    }
}

#[test]
fn a_failed_pr_head_read_posts_nothing_and_the_retry_names_the_pr_head() {
    let fake = Fake::new(vec![comment(1, "bot", &record("reviewer", "bot / w1"))]);
    fake.pr.set(false);
    let mut item = owed();
    assert!(run_owed(&fake, &mut item).is_err(), "the head is not known");
    assert_eq!(fake.posts(), 0);
    fake.pr.set(true);
    assert_eq!(run_owed(&fake, &mut item).expect("the retry").len(), 1);
    assert!(last_body(&fake).contains("Final head: 89abcdef"));
}

/// The owner lines of NeoTech/Camcraft#7797, #8297 and #8403, the records of
/// the issue: the agent id is the session part, the worker part names the task.
#[test]
fn the_records_of_the_issue_with_a_task_name_are_released() {
    for (me, task) in [
        ("cheese-codex", "cheese-codex-review-7797"),
        ("uma-codex", "uma-codex-review8297"),
        ("rock-codex", "rock-codex-train-8403"),
    ] {
        let body = record("reviewer", &format!("bot / {me} / {task}"));
        for agent in ["", &format!("\nAgent: {me} · bot")] {
            let thread = [comment(1, "bot", &format!("{body}{agent}"))];
            assert_eq!(open_records(&thread, "bot", me).len(), 1, "{me}{agent}");
        }
    }
}

/// `w1` is only the session that started the worker `w2`.
#[test]
fn the_record_of_a_worker_of_this_session_is_not_released() {
    let body = record("reviewer", "bot / w1 / w2");
    for agent in ["", "\nAgent: w2 · bot"] {
        let thread = [comment(1, "bot", &format!("{body}{agent}"))];
        assert!(open_records(&thread, "bot", "w1").is_empty(), "{agent}");
    }
    let login = [comment(1, "w1", &record("reviewer", "w1 / s / w1-x"))];
    assert!(
        open_records(&login, "w1", "w1").is_empty(),
        "the login part"
    );
}

#[test]
fn a_release_in_the_other_written_forms_counts() {
    let url = "https://github.com/a/b/pull/7#issuecomment-1";
    let mark = "<!-- ownership: reviewer-release -->";
    let open = |release: &str| {
        let thread = [
            comment(1, "bot", &record("reviewer", "bot / w1")),
            comment(2, "bot", release),
        ];
        open_records(&thread, "bot", "w1").len()
    };
    for release in [
        format!("{mark}\nRelease of {url}\nOwner: bot / w1\nState: released"),
        format!("- **Ownership release:** releases {url}\nState: released"),
        format!("{mark}\nOwner: bot / w1\nReleased: 2026-12-23T13:02:00Z"),
    ] {
        assert_eq!(open(&release), 0, "{release}");
    }
    for other in [
        // A plan, a different record, a different agent, a different role.
        format!("Release of {url} comes after the tests"),
        format!("{mark}\nRelease of {url}2\nOwner: bot / w1\nState: released"),
        format!("{mark}\nOwner: bot / w2\nReleased: 2026-12-23T13:02:00Z"),
        "<!-- ownership: writer-release -->\nOwner: bot / w1".to_string(),
    ] {
        assert_eq!(open(&other), 1, "{other}");
    }
}
