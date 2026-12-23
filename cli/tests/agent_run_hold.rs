//! `coor agent run` of NeoTech/agent-swarm#528: the pause status names the number of leases that the pause released, and a lost answer of the lease list is tried one more time; against the local test broker and fake tool programs.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::sync::atomic::Ordering;

    use super::common::agent_run::{term, term_session_pid, Agent};
    use super::common::{run, wait_for};

    /// Start a loop that the STOP file pauses, and wait for its monitor and
    /// for the end of the pause step. The loop writes the log line first, then
    /// releases the leases, then sends the status: a lease that a test takes
    /// before the status can be released by this first pause (#613).
    fn paused(agent: &Agent) -> std::process::Child {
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
