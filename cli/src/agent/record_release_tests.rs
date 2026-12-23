//! Tests of the ownership record release of #623: which record is this agent's, the release text, one post only, and the owed file.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use super::*;
use crate::agent::record_owed::{read_owed, write_owed, PENDING_FILE};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const PR_HEAD: &str = "89abcdef0123456789abcdef0123456789abcdef";

pub fn record(role: &str, owner: &str) -> String {
    format!(
        "<!-- ownership: {role} -->\nOwner: {owner}\nPR: https://github.com/a/b/pull/7\n\
         Starting head: {HEAD}\nExpected remote: {HEAD}\nStarted: 2026-12-23T13:00:00Z\nState: active"
    )
}

pub fn comment(n: usize, author: &str, body: &str) -> Comment {
    Comment {
        url: format!("https://github.com/a/b/pull/7#issuecomment-{n}"),
        author: author.into(),
        created: format!("2026-12-23T13:{:02}:00Z", n % 60),
        body: body.into(),
    }
}

/// Make the thread an issue: `/issues/` URLs and no PR head.
pub fn on_issue(fake: &Fake) {
    for c in fake.thread.borrow_mut().iter_mut() {
        c.url = c.url.replace("/pull/", "/issues/");
    }
    fake.pr.set(false);
}

/// A fake GitHub: one thread, the login `bot`, and a post that can fail.
pub struct Fake {
    pub thread: RefCell<Vec<Comment>>,
    pub calls: RefCell<Vec<String>>,
    /// 0: posts work; 1: the post fails; 2: the post arrives but the answer is lost.
    pub post_mode: Cell<u8>,
    /// False: the read of the PR head fails.
    pub pr: Cell<bool>,
}

impl Fake {
    pub fn new(thread: Vec<Comment>) -> Fake {
        Fake {
            thread: RefCell::new(thread),
            calls: RefCell::new(Vec::new()),
            post_mode: Cell::new(0),
            pr: Cell::new(true),
        }
    }

    pub fn posts(&self) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|c| c.contains("POST"))
            .count()
    }

    pub fn gh(&self, args: &[String], _left: Duration) -> Result<String, CoorError> {
        let line = args.join(" ");
        self.calls.borrow_mut().push(line.clone());
        let failed = || Err(CoorError::Transport("gh: no network".into()));
        if line.starts_with("api user") {
            return Ok("bot\n".into());
        }
        if line.contains("POST") {
            let mode = self.post_mode.get();
            if mode == 1 {
                return failed();
            }
            let body = args
                .iter()
                .find_map(|a| a.strip_prefix("body="))
                .unwrap_or("")
                .to_string();
            let n = self.thread.borrow().len() + 100;
            self.thread.borrow_mut().push(comment(n, "bot", &body));
            return if mode == 2 {
                failed()
            } else {
                Ok("url\n".into())
            };
        }
        if line.contains("/pulls/") {
            return if self.pr.get() {
                Ok(format!("{PR_HEAD}\n"))
            } else {
                failed()
            };
        }
        if line.contains("/comments") {
            let text: Vec<String> = self
                .thread
                .borrow()
                .iter()
                .map(|c| {
                    serde_json::json!({"url": c.url, "author": c.author,
                        "created": c.created, "body": c.body})
                    .to_string()
                })
                .collect();
            return Ok(text.join("\n"));
        }
        failed()
    }
}

pub fn owed() -> Owed {
    Owed {
        agent: "w1".into(),
        repo: "a/b".into(),
        login: None,
        number: 7,
        key: "issue:7".into(),
        reason: "the PAUSE file of the agent, for example a budget stop".into(),
        records: None,
        stopped: None,
    }
}

pub fn run(fake: &Fake) -> Result<Vec<String>, CoorError> {
    run_owed(fake, &mut owed())
}

pub fn run_owed(fake: &Fake, owed: &mut Owed) -> Result<Vec<String>, CoorError> {
    let gh = |args: &[String], left: Duration| fake.gh(args, left);
    let ctx = Ctx {
        gh: &gh,
        repo: "a/b",
        me: "w1",
        deadline: Instant::now() + BUDGET,
    };
    ctx.release("bot", owed)
}

#[test]
fn a_stop_during_a_review_posts_one_release_and_a_second_run_posts_none() {
    let fake = Fake::new(vec![comment(
        1,
        "bot",
        &record("reviewer", "bot / session 4 / w1"),
    )]);
    let posted = run(&fake).expect("the release is posted");
    assert_eq!(posted, ["https://github.com/a/b/pull/7#issuecomment-1"]);
    let text = fake.thread.borrow()[1].body.clone();
    assert!(
        text.starts_with("Ownership released: https://github.com/a/b/pull/7#issuecomment-1\n"),
        "{text}"
    );
    assert!(
        text.contains("\nRole: reviewer\nOwner: bot / session 4 / w1\n"),
        "{text}"
    );
    assert!(
        text.contains(&format!("\nFinal head: {PR_HEAD}\n")),
        "{text}"
    );
    assert!(
        text.contains("budget stop); no verdict was posted."),
        "{text}"
    );
    assert!(text.contains("left lease issue:7"), "{text}");
    assert!(run(&fake)
        .expect("the second run reads the thread")
        .is_empty());
    assert_eq!(fake.posts(), 1, "one release, not two");
}

#[test]
fn a_stop_with_no_record_posts_nothing() {
    let fake = Fake::new(vec![comment(1, "bot", "LGTM\n\nAgent: w1")]);
    assert!(run(&fake).expect("the thread is read").is_empty());
    assert_eq!(fake.posts(), 0);
    let calls = fake.calls.borrow();
    assert!(
        calls.iter().all(|c| !c.contains("/pulls/")),
        "no head read: {calls:?}"
    );
}

#[test]
fn the_record_of_another_agent_is_never_touched() {
    let fake = Fake::new(vec![
        // The same login, a different worker: w10 and a w1 in the session part.
        comment(1, "bot", &record("reviewer", "bot / session w1 / w10")),
        comment(4, "bot", &record("reviewer", "bot / w2 (for bot / w1 )")),
        // A different login with the same worker id.
        comment(2, "kim", &record("reviewer", "kim / session 2 / w1")),
        // The same login and id, but the record is not active.
        comment(
            3,
            "bot",
            &record("reviewer", "bot / w1").replace("State: active", "State: released"),
        ),
    ]);
    assert!(run(&fake).expect("the thread is read").is_empty());
    assert_eq!(fake.posts(), 0);
}

#[test]
fn a_record_released_by_a_person_is_not_released_again() {
    let url = "https://github.com/a/b/pull/7#issuecomment-1";
    let fake = Fake::new(vec![
        comment(1, "bot", &record("reviewer", "bot / w1")),
        comment(
            2,
            "owner",
            &format!("Ownership released: <{url}>\nRole: reviewer"),
        ),
    ]);
    assert!(run(&fake).expect("the thread is read").is_empty());
    assert_eq!(fake.posts(), 0);
}

#[test]
fn a_release_by_hand_in_another_form_counts_and_a_longer_id_does_not() {
    let forms = [
        "Ownership released: [the record](https://github.com/a/b/pull/7#issuecomment-1)",
        "Ownership released: https://github.com/a/b/pull/7#issuecomment-1 (by hand)",
        "Ownership released: https://github.com/a/b/issues/7#issuecomment-1",
    ];
    for form in forms {
        let fake = Fake::new(vec![
            comment(1, "bot", &record("reviewer", "bot / w1")),
            comment(2, "owner", form),
        ]);
        assert!(run(&fake).expect("the thread is read").is_empty(), "{form}");
        assert_eq!(fake.posts(), 0, "{form}");
    }
    let other = "Ownership released: https://github.com/a/b/pull/7#issuecomment-12";
    let fake = Fake::new(vec![
        comment(1, "bot", &record("reviewer", "bot / w1")),
        comment(2, "owner", other),
    ]);
    assert_eq!(
        run(&fake).expect("posted").len(),
        1,
        "issuecomment-12 is not -1"
    );
}

#[test]
fn a_takeover_record_is_released_as_a_writer() {
    let fake = Fake::new(vec![comment(1, "bot", &record("takeover", "bot / w1"))]);
    run(&fake).expect("posted");
    let text = fake.thread.borrow()[1].body.clone();
    assert!(text.contains("\nRole: writer\n"), "{text}");
}

#[test]
fn a_failed_post_is_tried_again_and_a_lost_answer_is_not_posted_twice() {
    let fake = Fake::new(vec![comment(1, "bot", &record("reviewer", "bot / w1"))]);
    fake.post_mode.set(1);
    assert!(run(&fake).is_err());
    fake.post_mode.set(0);
    assert_eq!(run(&fake).expect("the retry posts").len(), 1);
    assert_eq!(fake.thread.borrow().len(), 2);

    let lost = Fake::new(vec![comment(1, "bot", &record("reviewer", "bot / w1"))]);
    lost.post_mode.set(2);
    assert!(run(&lost).is_err(), "the answer of the post was lost");
    lost.post_mode.set(0);
    assert!(run(&lost).expect("the retry reads the thread").is_empty());
    assert_eq!(
        lost.thread.borrow().len(),
        2,
        "the release is in the thread one time"
    );
}

#[test]
fn a_writer_record_on_an_issue_names_its_last_head_and_a_later_comment() {
    let fake = Fake::new(vec![
        comment(
            1,
            "bot",
            &format!("claimed: w1\n{}", record("writer", "bot / s / w1")),
        ),
        comment(
            2,
            "bot",
            &format!(
                "Progress of https://github.com/a/b/issues/7#issuecomment-1\n\
                 Published head: {PR_HEAD}\nExpected remote: {PR_HEAD}"
            ),
        ),
    ]);
    on_issue(&fake);
    run(&fake).expect("the release is posted");
    let text = fake.thread.borrow()[2].body.clone();
    assert!(
        text.contains(&format!("\nFinal head: {PR_HEAD}\n")),
        "{text}"
    );
    assert!(
        text.contains("a later comment of this agent holds any result"),
        "{text}"
    );
}

#[test]
fn no_call_starts_after_the_time_limit() {
    let fake = Fake::new(vec![comment(1, "bot", &record("reviewer", "bot / w1"))]);
    let gh = |args: &[String], left: Duration| fake.gh(args, left);
    let ctx = Ctx {
        gh: &gh,
        repo: "a/b",
        me: "w1",
        deadline: Instant::now(),
    };
    assert!(ctx.release("bot", &mut owed()).is_err());
    assert!(fake.calls.borrow().is_empty());
}

#[test]
fn the_thread_of_a_key() {
    assert_eq!(thread_of("issue:7797"), Some(7797));
    assert_eq!(thread_of("file:pr/14"), Some(14));
    for key in [
        "review",
        "issue:07",
        "issue:",
        "file:CHANGELOG.md",
        "file:pr/1/x",
        "coordinator:main",
    ] {
        assert_eq!(thread_of(key), None, "{key}");
    }
}

#[test]
fn the_owed_file_keeps_its_entries_and_none_is_no_file() {
    let dir = std::env::temp_dir().join(format!("coor-623-owed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join(PENDING_FILE);
    assert!(read_owed(&path).expect("no file").is_empty());
    write_owed(&path, &[owed()]).expect("written");
    assert_eq!(read_owed(&path).expect("read"), [owed()]);
    write_owed(&path, &[]).expect("removed");
    assert!(!path.exists());
    std::fs::write(&path, "{").expect("bad file");
    assert!(read_owed(&path).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
