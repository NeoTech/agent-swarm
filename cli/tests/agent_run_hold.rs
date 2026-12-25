//! `coor agent run` of NeoTech/agent-swarm#528: the pause status names the number of leases that the pause released, and a lost answer of the lease list is tried one more time; against the local test broker and fake tool programs.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::sync::atomic::Ordering;

    use super::common::agent_run::{signal, term, term_session_pid, Agent};
    use super::common::tied::Started;
    use super::common::{run, wait_for};

    /// Start a loop that the STOP file pauses, and wait for its monitor and
    /// for the end of the pause step. The loop writes the log line first, then
    /// releases the leases, then sends the status: a lease that a test takes
    /// before the status can be released by this first pause (#613).
    fn paused(agent: &Agent) -> Started {
        std::fs::write(agent.root().join("STOP"), "by hand\n").unwrap();
        let child = agent.spawn(&[], "ok");
        agent.wait_log("pause: the STOP file", 10);
        wait_for("the subscribe", || !agent.f.broker.subscribes().is_empty());
        wait_for("the status of the STOP file", || {
            !stopped_texts(agent).is_empty()
        });
        child
    }

    fn take(agent: &Agent, issue: &str) {
        let take = run::coor(&agent.root().join("coor"), &["lease", "take", issue]);
        assert_eq!(take.code, Some(0), "{}", take.stderr);
    }

    /// A HOLD with a broker time in the future, so that it is fresh.
    fn hold_all(agent: &Agent) {
        agent.f.broker.push_raw(serde_json::json!({
            "v": 1, "channel": "NeoTech/Camcraft", "ts": "2099-01-01T00:00:00.000Z",
            "kind": "msg", "from": "lead", "to": "all", "body": "HOLD all: the week is used up"
        }));
        agent.wait_log("HOLD all from lead (seq 1 from lead): no new round", 10);
    }

    fn stopped_texts(agent: &Agent) -> Vec<String> {
        let statuses = agent.f.broker.state.statuses.lock().unwrap();
        statuses
            .iter()
            .filter(|status| status["state"] == "stopped")
            .filter_map(|status| status["text"].as_str().map(str::to_string))
            .collect()
    }

    #[test]
    fn the_pause_status_names_the_number_of_released_leases() {
        let agent = Agent::new("claude", &[]);
        let mut child = paused(&agent);
        // The pause of the STOP file released nothing: its text has no count.
        let first = stopped_texts(&agent);
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(!first[0].contains("released"), "{first:?}");
        take(&agent, "7");
        take(&agent, "8");
        hold_all(&agent);
        std::fs::remove_file(agent.root().join("STOP")).unwrap();
        agent.wait_log("pause: HOLD all from lead", 10);
        agent.wait_log("released the lease issue:8 at the pause", 10);
        wait_for("the status with the count", || {
            stopped_texts(&agent).contains(&"HOLD all from lead; released 2 leases".to_string())
        });
        assert!(agent.calls().is_empty(), "a session started");
        term(&child);
        assert!(child.wait().unwrap().success());
        agent.assert_no_token(&[]);
    }

    #[test]
    fn a_hold_during_a_session_names_the_leases_that_the_session_end_released() {
        let agent = Agent::new("claude", &[]);
        let mut child = agent.spawn(&[], "hang");
        let (tool, sleeper) = agent.session_pids();
        take(&agent, "7");
        hold_all(&agent);
        // The session ends: its end releases the lease, then the loop pauses.
        term_session_pid(&tool);
        term_session_pid(&sleeper);
        agent.wait_log("released the lease issue:7 after the session", 10);
        agent.wait_log("pause: HOLD all from lead", 10);
        wait_for("the status with the count", || {
            stopped_texts(&agent).contains(&"HOLD all from lead; released 1 lease".to_string())
        });
        term(&child);
        assert!(child.wait().unwrap().success());
    }

    /// One active reviewer record of this agent on PR 7, as in the issue #623.
    fn reviewer_record(agent: &Agent) {
        let record = "<!-- ownership: reviewer -->\nOwner: bot / sender-from-token / review-7\n\
                      State: active\nAgent: sender-from-token · human";
        let line = serde_json::json!({"url": "https://github.com/a/b/pull/7#issuecomment-1",
            "author": "bot", "created": "2026-12-23T13:00:00Z", "body": record});
        std::fs::write(agent.fake.join("gh.thread"), format!("{line}\n")).unwrap();
    }

    /// The one release that the fake `gh` got, with its reason.
    fn assert_one_release(agent: &Agent, reason: &str) {
        let posts = std::fs::read_to_string(agent.fake.join("gh.posts")).unwrap();
        assert_eq!(posts.matches("Ownership released:").count(), 1, "{posts}");
        assert!(posts.contains("/issues/7/comments"), "{posts}");
        let result = format!("stopped ({reason}); no verdict was posted");
        assert!(posts.contains(&result), "{posts}");
        assert!(!agent.root().join("record-release.json").exists());
    }

    const PAUSE: &str = "the PAUSE file of the agent, for example a budget stop";

    /// #623: the release of a left lease at a pause releases the open
    /// ownership record of this agent on that thread, one time.
    #[test]
    fn a_pause_releases_the_open_ownership_record_of_the_released_lease() {
        let agent = Agent::new("claude", &[]);
        let mut child = paused(&agent);
        take(&agent, "7");
        reviewer_record(&agent);
        hold_all(&agent);
        std::fs::remove_file(agent.root().join("STOP")).unwrap();
        agent.wait_log("released the ownership record https://", 10);
        term(&child);
        assert!(child.wait().unwrap().success());
        assert_one_release(&agent, "a HOLD");
    }

    /// #623: a kill after the lease release and before the answer of GitHub
    /// does not lose the record: the next start releases it, one time.
    #[test]
    fn a_kill_during_the_record_release_leaves_it_for_the_next_start() {
        let agent = Agent::new("claude", &[]);
        let mut child = paused(&agent);
        take(&agent, "7");
        reviewer_record(&agent);
        let slow = agent.fake.join("gh.slow");
        std::fs::write(&slow, "").unwrap();
        // The pause reason changes from STOP to PAUSE: a new pause step.
        let pause = agent.root().join("PAUSE");
        std::fs::write(&pause, "hour budget used\n").unwrap();
        std::fs::remove_file(agent.root().join("STOP")).unwrap();
        agent.wait_log("released the lease issue:7 at the pause", 10);
        signal(&child, "KILL");
        child.wait().unwrap();
        // The entry has the login from its first write (PR #624).
        let kept = std::fs::read_to_string(agent.root().join("record-release.json")).unwrap();
        assert!(kept.contains("\"login\": \"bot\""), "{kept}");
        std::fs::remove_file(&slow).unwrap();
        std::fs::remove_file(&pause).unwrap();
        let next = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(next.code, Some(0), "{}", next.stderr);
        assert_one_release(&agent, PAUSE);
    }

    /// #623: `gh` fails at the stop (no network). The login is known from the
    /// round start, so the release is kept and the next start does it.
    #[test]
    fn a_stop_with_no_network_leaves_the_record_release_for_the_next_start() {
        let agent = Agent::new("claude", &[]);
        let mut child = agent.spawn(&[], "hang");
        let (tool, sleeper) = agent.session_pids();
        take(&agent, "7");
        reviewer_record(&agent);
        let (down, pause) = (agent.fake.join("gh.down"), agent.root().join("PAUSE"));
        std::fs::write(&down, "").unwrap();
        std::fs::write(&pause, "hour budget used\n").unwrap();
        term_session_pid(&tool);
        term_session_pid(&sleeper);
        agent.wait_log("cannot release the ownership record on #7", 10);
        term(&child);
        assert!(child.wait().unwrap().success());
        assert!(agent.root().join("record-release.json").exists());
        std::fs::remove_file(&down).unwrap();
        std::fs::remove_file(&pause).unwrap();
        let next = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(next.code, Some(0), "{}", next.stderr);
        assert_one_release(&agent, PAUSE);
    }

    /// #623: with no REPO nothing is sure: no call, no kept entry, one line.
    #[test]
    fn a_stop_with_no_repo_releases_no_record_and_says_so() {
        let agent = Agent::new("claude", &[("REPO", "")]);
        let mut child = paused(&agent);
        take(&agent, "7");
        hold_all(&agent);
        std::fs::remove_file(agent.root().join("STOP")).unwrap();
        agent.wait_log("released the lease issue:7 at the pause", 10);
        agent.wait_log("cannot release an ownership record: REPO of agent.env", 10);
        term(&child);
        assert!(child.wait().unwrap().success());
        assert!(!agent.root().join("record-release.json").exists());
        assert!(!agent.fake.join("gh.calls").exists(), "a call was made");
    }

    /// Lose the answer of the next lease release, which the broker does. With
    /// `lists` false, each lease list after it fails too.
    fn lose_the_release_answer(agent: &Agent, lists: bool) {
        let state = agent.f.broker.state.clone();
        let hook = move |_: &mut std::collections::BTreeMap<String, serde_json::Value>| {
            state.leases.refuse_lists.store(!lists, Ordering::SeqCst);
            state.leases.drop_answers.store(1, Ordering::SeqCst);
        };
        let leases = &agent.f.broker.state.leases;
        *leases.on_release.lock().unwrap() = Some(Box::new(hook));
    }

    /// #626: the lease list shows that the release with the lost answer was
    /// done, so the same stop releases the record.
    #[test]
    fn a_lost_answer_of_the_lease_release_still_releases_the_record() {
        let agent = Agent::new("claude", &[]);
        let mut child = paused(&agent);
        take(&agent, "7");
        reviewer_record(&agent);
        lose_the_release_answer(&agent, true);
        hold_all(&agent);
        std::fs::remove_file(agent.root().join("STOP")).unwrap();
        agent.wait_log("released the lease issue:7 at the pause (its answer", 10);
        agent.wait_log("released the ownership record https://", 10);
        wait_for("the status with the count", || {
            stopped_texts(&agent).contains(&"HOLD all from lead; released 1 lease".to_string())
        });
        term(&child);
        assert!(child.wait().unwrap().success());
        assert_one_release(&agent, "a HOLD");
    }

    /// #626: with no lease list the result is not known. The record stays
    /// open until a round start sees that the lease is gone.
    #[test]
    fn a_lease_release_with_no_known_result_keeps_the_record_release() {
        let agent = Agent::new("claude", &[]);
        let mut child = paused(&agent);
        take(&agent, "7");
        reviewer_record(&agent);
        lose_the_release_answer(&agent, false);
        let pause = agent.root().join("PAUSE");
        std::fs::write(&pause, "hour budget used\n").unwrap();
        std::fs::remove_file(agent.root().join("STOP")).unwrap();
        agent.wait_log("the result of the release of the lease issue:7 is not", 10);
        term(&child);
        assert!(child.wait().unwrap().success());
        assert!(!agent.fake.join("gh.posts").exists(), "a post was made");
        assert!(agent.root().join("record-release.json").exists());
        std::fs::remove_file(&pause).unwrap();
        // The first round has no lease list: the entry waits.
        let first = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(first.code, Some(0), "{}", first.stderr);
        assert!(!agent.fake.join("gh.posts").exists(), "a post was made");
        let leases = &agent.f.broker.state.leases;
        leases.refuse_lists.store(false, Ordering::SeqCst);
        let next = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(next.code, Some(0), "{}", next.stderr);
        assert_one_release(&agent, PAUSE);
    }

    /// #626: the agent took the lease again before the retry. The kept entry
    /// goes, and the end of the new lease releases the record, one time.
    #[test]
    fn a_kept_release_with_a_live_lease_is_left_to_the_end_of_that_lease() {
        let agent = Agent::new("claude", &[]);
        let mut child = paused(&agent);
        take(&agent, "7");
        reviewer_record(&agent);
        lose_the_release_answer(&agent, false);
        let pause = agent.root().join("PAUSE");
        std::fs::write(&pause, "hour budget used\n").unwrap();
        std::fs::remove_file(agent.root().join("STOP")).unwrap();
        agent.wait_log("the result of the release of the lease issue:7 is not", 10);
        term(&child);
        assert!(child.wait().unwrap().success());
        take(&agent, "7");
        let leases = &agent.f.broker.state.leases;
        leases.refuse_lists.store(false, Ordering::SeqCst);
        std::fs::remove_file(&pause).unwrap();
        let next = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(next.code, Some(0), "{}", next.stderr);
        assert_one_release(&agent, "session ended");
    }

    /// #626: one of the two leases of thread 7 is refused at the pause. The
    /// record stays until the end of the loop releases that lease too.
    #[test]
    fn a_thread_with_a_lease_that_is_left_keeps_its_record() {
        let agent = Agent::new("claude", &[]);
        let mut child = paused(&agent);
        take(&agent, "7");
        take(&agent, "file:pr/7");
        reviewer_record(&agent);
        let leases = &agent.f.broker.state.leases;
        leases.fail_releases.store(1, Ordering::SeqCst);
        hold_all(&agent);
        std::fs::remove_file(agent.root().join("STOP")).unwrap();
        wait_for("the status with the count", || {
            stopped_texts(&agent).contains(&"HOLD all from lead; released 1 lease".to_string())
        });
        let log = agent.log();
        assert!(log.contains("cannot release the lease file:pr/7"), "{log}");
        assert!(!agent.fake.join("gh.posts").exists(), "a post was made");
        term(&child);
        assert!(child.wait().unwrap().success());
        assert_one_release(&agent, "a HOLD");
    }

    /// #626: the lease names issue 7 and links PR 9; the record is on PR 9.
    #[test]
    fn a_record_on_the_linked_pr_of_an_issue_lease_is_released() {
        let agent = Agent::new("claude", &[]);
        let mut child = paused(&agent);
        let home = agent.root().join("coor");
        let taken = run::coor(&home, &["lease", "take", "7", "--pr", "9"]);
        assert_eq!(taken.code, Some(0), "{}", taken.stderr);
        reviewer_record(&agent);
        let thread = agent.fake.join("gh.thread");
        let record = std::fs::read_to_string(&thread).unwrap();
        std::fs::remove_file(&thread).unwrap();
        let record = record.replace("/pull/7#", "/pull/9#");
        std::fs::write(agent.fake.join("gh.thread.9"), record).unwrap();
        hold_all(&agent);
        std::fs::remove_file(agent.root().join("STOP")).unwrap();
        agent.wait_log("released the ownership record https://", 10);
        term(&child);
        assert!(child.wait().unwrap().success());
        let posts = std::fs::read_to_string(agent.fake.join("gh.posts")).unwrap();
        assert_eq!(posts.matches("Ownership released:").count(), 1, "{posts}");
        assert!(posts.contains("/issues/9/comments"), "{posts}");
        assert!(posts.contains("left lease issue:7"), "{posts}");
    }

    /// The case of #595: the process ended and was reaped before the signal.
    #[test]
    fn a_signal_to_a_session_process_that_is_gone_is_no_failure() {
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        let pid = gone.id().to_string();
        assert!(gone.wait().unwrap().success());
        term_session_pid(&pid);
    }

    #[test]
    fn a_lost_answer_of_the_lease_list_does_not_keep_the_leases_at_the_pause() {
        let agent = Agent::new("codex", &[]);
        let mut child = paused(&agent);
        take(&agent, "7");
        hold_all(&agent);
        // The first lease list of the pause gets no answer.
        agent
            .f
            .broker
            .state
            .leases
            .drop_answers
            .store(1, Ordering::SeqCst);
        std::fs::remove_file(agent.root().join("STOP")).unwrap();
        agent.wait_log("released the lease issue:7 at the pause", 10);
        assert!(
            !agent.log().contains("cannot list the leases"),
            "{}",
            agent.log()
        );
        wait_for("the status with the count", || {
            stopped_texts(&agent).contains(&"HOLD all from lead; released 1 lease".to_string())
        });
        term(&child);
        assert!(child.wait().unwrap().success());
    }
}
