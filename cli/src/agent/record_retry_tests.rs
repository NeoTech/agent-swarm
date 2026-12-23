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

#[test]
fn a_second_agent_on_the_login_gives_no_head_and_no_result() {
    for by in ["Agent: w2 · Codex", "Owner: bot / session w1 / w2"] {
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
    let fake = Fake::new(vec![
        comment(1, "bot", &record("reviewer", "bot / w1")),
        comment(2, "bot", &format!("Published head: {OTHER_HEAD}")),
    ]);
    on_issue(&fake);
    run(&fake).expect("posted");
    let text = last_body(&fake);
    assert!(text.contains("Final head: unknown"), "{text}");
    assert!(text.contains("a later comment names no agent"), "{text}");
    assert!(!text.contains("no verdict was posted"), "{text}");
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
