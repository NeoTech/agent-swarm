//! Tests of the ownership record release of #623: only a record that is surely this agent's own, the release text, one post only, and the owed file.

use std::cell::{Cell, RefCell};

use super::*;
use crate::agent::record_owed::{read_owed, write_owed, PENDING_FILE};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const PR_HEAD: &str = "89abcdef0123456789abcdef0123456789abcdef";
const URL: &str = "https://github.com/a/b/pull/7#issuecomment-1";

fn record(role: &str, owner: &str) -> String {
    format!(
        "<!-- ownership: {role} -->\nOwner: {owner}\nPR: https://github.com/a/b/pull/7\n\
         Starting head: {HEAD}\nStarted: 2026-12-23T13:00:00Z\nState: active"
    )
}

/// Comment `n` is of 13:`n`; the stop is at 13:30.
fn comment(n: usize, author: &str, body: &str) -> Comment {
    Comment {
        url: format!("https://github.com/a/b/pull/7#issuecomment-{n}"),
        author: author.into(),
        created: format!("2026-12-23T13:{:02}:00Z", n % 60),
        body: body.into(),
    }
}

/// A fake GitHub: one thread and a post that can fail.
struct Fake {
    thread: RefCell<Vec<Comment>>,
    calls: RefCell<Vec<String>>,
    /// 0: posts work; 1: the post fails; 2: it arrives but the answer is lost.
    post_mode: Cell<u8>,
    /// False: the read of the PR head fails.
    pr: Cell<bool>,
}

impl Fake {
    fn new(thread: Vec<Comment>) -> Fake {
        Fake {
            thread: RefCell::new(thread),
            calls: RefCell::default(),
            post_mode: Cell::new(0),
            pr: Cell::new(true),
        }
    }

    fn posts(&self) -> usize {
        let calls = self.calls.borrow();
        calls.iter().filter(|c| c.contains("POST")).count()
    }

    fn last(&self) -> String {
        let thread = self.thread.borrow();
        thread.last().expect("a comment").body.clone()
    }

    fn gh(&self, args: &[String]) -> Result<String, CoorError> {
        let line = args.join(" ");
        self.calls.borrow_mut().push(line.clone());
        let failed = || Err(CoorError::Transport("gh: no network".into()));
        if line.contains("POST") {
            if self.post_mode.get() == 1 {
                return failed();
            }
            let body = args.iter().find_map(|a| a.strip_prefix("body="));
            let n = self.thread.borrow().len() + 40;
            let post = comment(n, "bot", body.expect("a body"));
            self.thread.borrow_mut().push(post);
            return match self.post_mode.get() {
                2 => failed(),
                _ => Ok("url\n".into()),
            };
        }
        if line.contains("/pulls/") {
            return match self.pr.get() {
                true => Ok(format!("{PR_HEAD}\n")),
                false => failed(),
            };
        }
        let json = |c: &Comment| {
            serde_json::json!({"url": c.url, "author": c.author, "created": c.created,
                "body": c.body})
            .to_string()
        };
        let text: Vec<String> = self.thread.borrow().iter().map(json).collect();
        Ok(text.join("\n"))
    }

    fn release(&self, repo: &str, me: &str, login: &str) -> Result<Vec<String>, CoorError> {
        let gh = |args: &[String], _: Duration| self.gh(args);
        let deadline = Instant::now() + BUDGET;
        let ctx = Ctx {
            gh: &gh,
            repo,
            me,
            deadline,
        };
        ctx.release(login, &owed())
    }

    fn run(&self) -> Result<Vec<String>, CoorError> {
        self.release("a/b", "w1", "bot")
    }
}

fn owed() -> Owed {
    Owed {
        agent: "w1".into(),
        repo: "a/b".into(),
        login: "bot".into(),
        number: 7,
        key: "issue:7".into(),
        reason: "session ended".into(),
        stopped: "2026-12-23T13:30:00Z".into(),
    }
}

/// One reviewer record of w1 with these later comments of the login.
fn thread(later: &[&str]) -> Fake {
    let mut thread = vec![comment(1, "bot", &record("reviewer", "bot / s / w1"))];
    for (at, body) in later.iter().enumerate() {
        thread.push(comment(at + 2, "bot", body));
    }
    Fake::new(thread)
}

#[test]
fn a_stop_during_a_review_posts_one_release_and_a_second_run_posts_none() {
    let fake = thread(&[]);
    let lines = fake.run().expect("posted");
    assert_eq!(lines, [format!("released the ownership record {URL}")]);
    assert_eq!(
        fake.last(),
        format!(
            "Ownership released: {URL}\nRole: reviewer\nOwner: bot / s / w1\nFinal head: {PR_HEAD}\n\
             Result: stopped (session ended); no verdict was posted. coor agent run released the \
             left lease issue:7 of this agent.\n\nAgent: w1 · coor agent run"
        )
    );
    assert!(fake.run().expect("read").is_empty());
    assert_eq!(fake.posts(), 1, "one release, not two");
}

#[test]
fn a_stop_with_no_record_posts_nothing() {
    let fake = Fake::new(vec![comment(1, "bot", "LGTM\n\nAgent: w1")]);
    assert!(fake.run().expect("read").is_empty());
    assert_eq!(fake.calls.borrow().len(), 1, "only the thread is read");
}

/// The `Agent:` line decides; with no such line, the last part of `Owner:`.
#[test]
fn a_record_is_own_only_with_the_exact_agent_id() {
    for (owner, agent, want) in [
        // The form of the records of the issue (NeoTech/Camcraft#7797).
        ("bot / w1 / w1-review-7", "Agent: w1 · human", Own::Yes),
        ("bot / s / w1", "", Own::Yes),
        ("bot / s / w1", "Agent: w1", Own::Yes),
        // One record never matches two agents (PR #624): the line of w1 wins.
        ("bot / s / w2", "Agent: w1", Own::Yes),
        ("bot / s / w1", "Agent: w2", Own::No),
        ("bot / s / w10", "", Own::No),
        ("bot / session w1 / w2", "", Own::No),
        // Not sure: a list, a different text, or no exact id.
        ("bot / w1 / w2", "", Own::Unsure),
        ("bot / w1 / w1-review-7", "", Own::Unsure),
        ("bot / s / w2, w1", "", Own::Unsure),
        ("bot / w2, bot / w1", "", Own::Unsure),
        ("bot / w2 and bot / w1", "", Own::Unsure),
        ("bot / s / w1 (for w2)", "", Own::Unsure),
        ("bot / s / w1", "Agent: w1, w2", Own::Unsure),
        ("bot / s / w1", "Agent: w2 (covering w1)", Own::Unsure),
        ("bot / s / w1", "Agent: w1\nAgent: w2", Own::Unsure),
    ] {
        let body = format!("{}\n{agent}", record("reviewer", owner));
        assert_eq!(own(&body, "w1"), want, "{owner} | {agent}");
        let fake = Fake::new(vec![comment(1, "bot", &body)]);
        let lines = fake.run().expect("read");
        assert_eq!(fake.posts(), usize::from(want == Own::Yes), "{body}");
        let left = lines.iter().filter(|l| l.starts_with("left ")).count();
        assert_eq!(left, usize::from(want == Own::Unsure), "{lines:?}");
    }
}

#[test]
fn a_record_of_another_login_or_one_that_is_not_active_is_never_touched() {
    let body = record("reviewer", "bot / s / w1");
    let ended = body.replace("State: active", "State: released");
    let fake = Fake::new(vec![comment(1, "kim", &body), comment(2, "bot", &ended)]);
    assert!(fake.run().expect("read").is_empty());
    assert_eq!(fake.posts(), 0);
}

#[test]
fn an_entry_of_another_agent_repository_or_login_posts_nothing() {
    for (repo, me, login) in [
        ("a/b", "w2", "bot"),
        ("a/c", "w1", "bot"),
        ("a/b", "w1", "kim"),
    ] {
        let theirs = record("reviewer", &format!("{login} / s / {me}"));
        let fake = Fake::new(vec![comment(1, login, &theirs)]);
        assert!(fake.release(repo, me, login).is_err(), "{repo} {me}");
        assert!(fake.calls.borrow().is_empty());
    }
}

#[test]
fn a_record_that_is_not_older_than_the_stop_stays_open() {
    let body = record("reviewer", "bot / s / w1");
    let fake = Fake::new(vec![comment(30, "bot", &body), comment(31, "bot", &body)]);
    let lines = fake.run().expect("read");
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].ends_with("it is not older than the stop"));
    assert_eq!(fake.posts(), 0);
}

#[test]
fn a_release_in_any_form_is_not_posted_again() {
    let mark = "<!-- ownership: reviewer-release -->";
    for sure in [
        format!("Ownership released: <{URL}>"),
        format!("- **Ownership released:** [the record]({URL}) by hand"),
        "Ownership released: https://github.com/a/b/issues/7#issuecomment-1".to_string(),
    ] {
        let fake = thread(&[&sure]);
        assert!(fake.run().expect("read").is_empty(), "{sure}");
        assert_eq!(fake.posts(), 0, "{sure}");
    }
    for unsure in [
        format!("{mark}\nRelease of {URL}\nState: released"),
        format!("**Ownership release:** {URL}"),
        format!("{mark}\nOwner: bot / s / w1"),
    ] {
        let fake = thread(&[&unsure]);
        let lines = fake.run().expect("read");
        assert!(lines[0].ends_with("can be its release"), "{lines:?}");
        assert_eq!(fake.posts(), 0, "{unsure}");
    }
    for other in [
        format!("Ownership released: {URL}2"),
        format!("{mark}\nOwner: bot / s / w2"),
    ] {
        let fake = thread(&[&other]);
        fake.run().expect("posted");
        assert_eq!(fake.posts(), 1, "{other}");
    }
}

#[test]
fn only_a_comment_of_another_agent_keeps_no_verdict_was_posted() {
    for (by, want) in [
        ("Agent: w2 · human", "no verdict was posted"),
        ("Agent: w1 · human", "a later comment can hold the result"),
        ("LGTM", "a later comment can hold the result"),
    ] {
        let fake = thread(&[&format!("Published head: {HEAD}\n{by}")]);
        fake.run().expect("posted");
        let text = fake.last();
        assert!(text.contains(want), "{text}");
        assert!(!text.contains(HEAD), "{text}");
    }
}

#[test]
fn a_takeover_on_an_issue_is_a_writer_with_an_unknown_head() {
    let mut item = comment(1, "bot", &record("takeover", "bot / s / w1"));
    item.url = item.url.replace("/pull/", "/issues/");
    let fake = Fake::new(vec![item]);
    fake.pr.set(false);
    fake.run().expect("posted");
    let text = fake.last();
    assert!(text.contains("\nRole: writer\n"), "{text}");
    assert!(text.contains("\nFinal head: unknown\n"), "{text}");
}

#[test]
fn a_failed_post_is_tried_again_and_a_lost_answer_is_not_posted_twice() {
    let fake = thread(&[]);
    fake.pr.set(false);
    assert!(fake.run().is_err(), "the head is not known");
    assert_eq!(fake.posts(), 0);
    fake.pr.set(true);
    fake.post_mode.set(1);
    assert!(fake.run().is_err());
    fake.post_mode.set(2);
    assert!(fake.run().is_err(), "the answer of the post was lost");
    fake.post_mode.set(0);
    assert!(fake.run().expect("read").is_empty());
    assert_eq!(fake.thread.borrow().len(), 2, "one release in the thread");
}

#[test]
fn no_call_starts_after_the_time_limit() {
    let fake = thread(&[]);
    let gh = |args: &[String], _: Duration| fake.gh(args);
    let ctx = Ctx {
        gh: &gh,
        repo: "a/b",
        me: "w1",
        deadline: Instant::now(),
    };
    assert!(ctx.release("bot", &owed()).is_err());
    assert!(fake.calls.borrow().is_empty());
}

#[test]
fn the_thread_of_a_key() {
    assert_eq!(thread_of("issue:7797"), Some(7797));
    assert_eq!(thread_of("file:pr/14"), Some(14));
    for key in ["review", "issue:07", "issue:", "file:a.md", "file:pr/1/x"] {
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
    // An entry with no login is not valid: nobody knows whose it is.
    std::fs::write(&path, r#"[{"agent": "w1", "repo": "a/b"}]"#).expect("bad file");
    assert!(read_owed(&path).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
