//! `coor agent run` of NeoTech/agent-swarm#357: the loop sends the `session` status again while a session runs, tries a lost send again, and leaves no `session` status after the round, against the local test broker and fake tool programs.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;

    use serde_json::Value;

    use super::common::agent_run::Agent;

    /// The state of each recorded status: `cleared` for a DELETE.
    fn states(agent: &Agent) -> Vec<String> {
        agent
            .f
            .broker
            .state
            .statuses
            .lock()
            .unwrap()
            .iter()
            .map(|v: &Value| {
                v["state"]
                    .as_str()
                    .map_or_else(|| "cleared".to_string(), str::to_string)
            })
            .collect()
    }

    #[test]
    fn a_long_session_sends_its_status_again_and_a_lost_send_is_tried_again() {
        let agent = Agent::new(
            "claude",
            &[("SESSION_BEAT_S", "1"), ("SESSION_TIMEOUT_S", "5")],
        );
        // The send of the session start is lost.
        *agent.f.broker.state.fail_status.lock().unwrap() = 1;
        let ran = agent.run(&["--rounds", "1"], "hang");
        assert_eq!(ran.code, Some(0), "{}\n{}", ran.stderr, agent.log());
        let states = states(&agent);
        let first = states.iter().position(|s| s == "session");
        let last = states.iter().rposition(|s| s == "session");
        let (Some(first), Some(last)) = (first, last) else {
            panic!(
                "no session status reached the broker: {states:?}\n{}",
                agent.log()
            );
        };
        // The lost send is tried again, and the beat repeats it while the
        // session runs (5 s with a 1 s beat).
        let sessions = states[first..=last]
            .iter()
            .filter(|s| *s == "session")
            .count();
        assert!(sessions >= 3, "{states:?}\n{}", agent.log());
        assert_eq!(sessions, last - first + 1, "{states:?}");
        // The session end replaces it, and no beat comes after the end.
        assert_eq!(
            states.get(last + 1).map(String::as_str),
            Some("sleeping"),
            "{states:?}"
        );
        let session_bodies: Vec<Value> = agent
            .f
            .broker
            .state
            .statuses
            .lock()
            .unwrap()
            .iter()
            .filter(|v| v["state"] == "session")
            .cloned()
            .collect();
        assert!(
            session_bodies.windows(2).all(|w| w[0] == w[1]),
            "{session_bodies:?}"
        );
        assert!(
            agent.log().contains("cannot report the status"),
            "{}",
            agent.log()
        );
    }

    #[test]
    fn a_session_with_no_beat_setting_sends_its_status_once() {
        let agent = Agent::new("claude", &[("SESSION_TIMEOUT_S", "3")]);
        let ran = agent.run(&["--rounds", "1"], "hang");
        assert_eq!(ran.code, Some(0), "{}\n{}", ran.stderr, agent.log());
        let states = states(&agent);
        let sessions = states.iter().filter(|s| *s == "session").count();
        assert_eq!(sessions, 1, "{states:?}");
    }

    #[test]
    fn a_round_that_fails_does_not_leave_the_session_status() {
        let agent = Agent::new("claude", &[]);
        // The session log cannot be made: the round fails after the session start status.
        let runs = agent.root().join("runs");
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::set_permissions(&runs, std::fs::Permissions::from_mode(0o555)).unwrap();
        let ran = agent.run(&["--rounds", "1"], "ok");
        std::fs::set_permissions(&runs, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(agent.log().contains("the round failed"), "{}", agent.log());
        assert_eq!(ran.code, Some(0), "{}\n{}", ran.stderr, agent.log());
        let states = states(&agent);
        let last = states.iter().rposition(|s| s == "session");
        assert!(last.is_some(), "{states:?}\n{}", agent.log());
        let after = &states[last.unwrap_or(0) + 1..];
        assert_eq!(
            after.first().map(String::as_str),
            Some("sleeping"),
            "{states:?}"
        );
    }
}
