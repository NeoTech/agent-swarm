//! `coor agent run` of NeoTech/agent-swarm#330: the STOP file, the PAUSE file (#537), the HOLD scopes, FREEZE, the inbox of a session, SIGTERM, and the jump of a monitor that is more than 1000 messages behind.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use super::common::agent_run::{alive, read, signal, term, Agent};
    use super::common::tied::Started;
    use super::common::wait_for;

    const ME: &str = "sender-from-token";

    /// Wait until the monitor of the loop has subscribed.
    fn subscribed(agent: &Agent) {
        let end = Instant::now() + Duration::from_secs(10);
        while agent.f.broker.subscribes().is_empty() {
            assert!(
                Instant::now() < end,
                "the monitor did not subscribe:\n{}",
                agent.log()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Store a message with a broker time in the future: the loop takes
    /// the earlier of it and its clock, so the HOLD is fresh (the mock
    /// broker stamps a fixed past time).
    fn push(agent: &Agent, from: &str, to: &str, body: &str) {
        agent.f.broker.push_raw(serde_json::json!({
            "v": 1, "channel": "NeoTech/Camcraft", "ts": "2099-01-01T00:00:00.000Z",
            "kind": "msg", "from": from, "to": to, "body": body
        }));
    }

    fn no_session_for(agent: &Agent, millis: u64) {
        std::thread::sleep(Duration::from_millis(millis));
        assert!(
            agent.calls().is_empty(),
            "a session started:\n{}",
            agent.log()
        );
    }

    #[test]
    fn stop_file_hold_scopes_and_freeze_pause_rounds_and_go_continues() {
        let agent = Agent::new("claude", &[]);
        let stop = agent.root().join("STOP");
        std::fs::write(&stop, "by hand\n").unwrap();
        let mut child = agent.spawn(&["--rounds", "1"], "ok");
        agent.wait_log("pause: the STOP file", 10);
        subscribed(&agent);
        // Plain HOLD and HOLD merges do not stop the agent: they go to the session.
        push(&agent, "lead", ME, "HOLD merges: main is red");
        agent.wait_log("HOLD merges from lead (seq 1 from lead): no stop", 10);
        push(&agent, "lead", ME, "HOLD");
        agent.wait_log("HOLD from lead (seq 2 from lead): no stop", 10);
        push(&agent, "lead", ME, "ORDER review #5");
        agent.wait_log("inbox: seq 3 from lead", 10);
        // HOLD all stops; the STOP file is no longer the only reason.
        push(&agent, "lead", "all", "HOLD all: release work");
        agent.wait_log("HOLD all from lead (seq 4 from lead): no new round", 10);
        std::fs::remove_file(&stop).unwrap();
        agent.wait_log("pause: HOLD all from lead", 10);
        push(&agent, "boss", ME, "FREEZE v2");
        agent.wait_log("FREEZE from boss (seq 5 from boss)", 10);
        // A GO of a different sender ends nothing.
        push(&agent, "stranger", ME, "GO");
        agent.wait_log("GO seq 6 from stranger: no hold of this sender", 10);
        push(&agent, "lead", "all", "GO");
        agent.wait_log(
            "GO ends HOLD merges from lead, HOLD from lead, HOLD all from lead",
            10,
        );
        agent.wait_log("pause: FREEZE from boss", 10);
        no_session_for(&agent, 1500);
        push(&agent, "boss", ME, "UNFREEZE");
        agent.wait_log("pause ended", 10);
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(15), "{}", agent.log());
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(agent.calls().len(), 1);
        // The session got the inbox file with the scoped holds and the order.
        let log = agent.log();
        let inbox = log
            .split("inbox ")
            .nth(1)
            .and_then(|rest| rest.split(',').next())
            .unwrap();
        let lines = read(std::path::Path::new(inbox));
        assert!(
            lines.contains("HOLD merges") && lines.contains("ORDER review #5"),
            "{lines}"
        );
        assert!(!lines.contains("HOLD all"), "{lines}");
        assert!(agent.calls()[0].contains(inbox));
        agent.assert_no_token(&[]);
    }

    #[test]
    fn the_pause_file_pauses_rounds_names_itself_in_the_status_and_its_removal_resumes() {
        let agent = Agent::new("claude", &[]);
        let pause = agent.root().join("PAUSE");
        std::fs::write(&pause, "pacer: hour budget used\nsecond line\n").unwrap();
        let mut child = agent.spawn(&["--rounds", "1"], "ok");
        agent.wait_log("pause: the PAUSE file: pacer: hour budget used (", 10);
        no_session_for(&agent, 1500);
        // The status of the agent names the file and its first line.
        let texts: Vec<String> = agent
            .f
            .broker
            .state
            .statuses
            .lock()
            .unwrap()
            .iter()
            .filter(|v| v["state"] == "stopped")
            .filter_map(|v| v["text"].as_str().map(str::to_string))
            .collect();
        assert!(
            texts
                .iter()
                .any(|t| t.starts_with("the PAUSE file: pacer: hour budget used (")),
            "{texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t.contains("second line")),
            "{texts:?}"
        );
        assert!(!agent.root().join("STOP").exists());
        std::fs::remove_file(&pause).unwrap();
        agent.wait_log("pause ended", 10);
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(15), "{}", agent.log());
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(agent.calls().len(), 1, "{}", agent.log());
    }

    #[test]
    fn a_pause_file_that_comes_during_the_preflight_starts_no_session() {
        let agent = Agent::new("claude", &[("PREFLIGHT", "on")]);
        let pause = agent.root().join("PAUSE");
        let once = agent.f.tmp.join("usage-ran");
        // The usage command of the first preflight writes PAUSE (a pacer
        // that acts while the preflight runs); unreadable usage is "full",
        // so the preflight itself passes.
        let script = format!(
            "[ -e '{once}' ] || {{ : > '{once}'; echo pacer > '{pause}'; }}",
            once = once.display(),
            pause = pause.display()
        );
        let config = agent.root().join("coor/config.toml");
        let mut text = std::fs::read_to_string(&config).unwrap();
        text.push_str(&format!(
            "\n[preflight.usage.claude]\nformat = \"used-lines\"\nunknown_action = \"full\"\ncommand = [\"/bin/sh\", \"-c\", {}]\n",
            serde_json::to_string(&script).unwrap()
        ));
        std::fs::write(&config, text).unwrap();
        let mut child = agent.spawn(&["--rounds", "1"], "ok");
        agent.wait_log("pause: the PAUSE file: pacer (", 30);
        no_session_for(&agent, 1500);
        std::fs::remove_file(&pause).unwrap();
        agent.wait_log("pause ended", 10);
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(30), "{}", agent.log());
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(agent.calls().len(), 1, "{}", agent.log());
    }

    #[test]
    fn a_pause_file_that_comes_during_the_process_request_starts_no_session() {
        let agent = Agent::new("claude", &[]);
        let pause = agent.root().join("PAUSE");
        // The broker writes PAUSE while it answers `GET /process`, the last
        // broker request of the round before the session (review round 4).
        *agent.f.broker.state.file_on_process.lock().unwrap() = Some(pause.clone());
        let mut child = agent.spawn(&["--rounds", "1"], "ok");
        agent.wait_log("pause: the PAUSE file: pacer (", 30);
        no_session_for(&agent, 1500);
        std::fs::remove_file(&pause).unwrap();
        agent.wait_log("pause ended", 10);
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(30), "{}", agent.log());
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(agent.calls().len(), 1, "{}", agent.log());
    }

    #[test]
    fn a_pause_file_that_comes_during_the_session_status_starts_no_session_and_keeps_the_inbox() {
        let agent = Agent::new("claude", &[]);
        let pause = agent.root().join("PAUSE");
        let new = agent.root().join("inbox.d/new.jsonl");
        std::fs::write(&new, "ORDER review #9\n").unwrap();
        // The broker writes PAUSE while it answers the slow `session` status
        // (the review at d6076c1): the tool must not run.
        *agent.f.broker.state.file_on_session.lock().unwrap() = Some(pause.clone());
        let mut child = agent.spawn(&["--rounds", "1"], "ok");
        agent.wait_log("pause: the PAUSE file: pacer (", 30);
        no_session_for(&agent, 1500);
        assert_eq!(read(&new), "ORDER review #9\n", "{}", agent.log());
        std::fs::remove_file(&pause).unwrap();
        agent.wait_log("pause ended", 10);
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(30), "{}", agent.log());
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(agent.calls().len(), 1, "{}", agent.log());
        assert!(!new.exists(), "the next session took the inbox");
    }

    #[test]
    fn a_hold_of_the_own_issue_stops_and_a_freeze_survives_a_restart() {
        let agent = Agent::new("codex", &[]);
        std::fs::write(agent.root().join("STOP"), "x\n").unwrap();
        let mut child = agent.spawn(&[], "ok");
        subscribed(&agent);
        push(&agent, "lead", ME, "HOLD #12 do not merge");
        agent.wait_log("HOLD #12 from lead (seq 1 from lead): no new round", 10);
        push(&agent, "boss", ME, "FREEZE");
        agent.wait_log("FREEZE from boss", 10);
        term(&child);
        assert!(child.wait().unwrap().success());
        let holds = read(&agent.root().join("holds.json"));
        assert!(holds.contains("Freeze") && holds.contains("#12"), "{holds}");
        // After a restart the FREEZE still pauses the loop.
        std::fs::remove_file(agent.root().join("STOP")).unwrap();
        let mut again = agent.spawn(&[], "ok");
        agent.wait_log("pause: HOLD #12 from lead", 10);
        no_session_for(&agent, 1000);
        term(&again);
        assert!(again.wait().unwrap().success());
    }

    #[test]
    fn a_process_that_a_session_leaves_in_the_background_ends_with_the_session() {
        let agent = Agent::new("claude", &[]);
        let ran = agent.run(&["--rounds", "1"], "background");
        assert_eq!(ran.code, Some(0), "{}", agent.log());
        let sleeper = read(&agent.fake.join("grandchild"));
        assert!(!sleeper.trim().is_empty());
        wait_for("the background process ended", || !alive(&sleeper));
        assert!(agent.log().contains("RESULT: DONE fake claude"));
    }

    #[test]
    fn sigterm_ends_the_session_its_processes_and_the_monitor() {
        let agent = Agent::new("grok", &[]);
        let mut child = agent.spawn(&[], "hang");
        let (tool, sleeper) = agent.session_pids();
        term(&child);
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "no end:\n{}",
                agent.log()
            );
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(status.success(), "{status:?}");
        wait_for("the session processes ended", || {
            !alive(&tool) && !alive(&sleeper)
        });
        let log = agent.log();
        assert!(
            log.contains("exit stopped") && log.contains("end: SIGTERM"),
            "{log}"
        );
        agent.assert_no_token(&[]);
    }

    #[test]
    fn a_broadcast_stop_word_with_a_word_after_it_is_never_silent() {
        let agent = Agent::new("claude", &[]);
        std::fs::write(agent.root().join("STOP"), "x\n").unwrap();
        let mut child = agent.spawn(&[], "ok");
        subscribed(&agent);
        push(&agent, "lead", "all", "HOLD everything");
        agent.wait_log(
            "HOLD seq 1 from lead: scope 'everything' is not this agent; not applied",
            10,
        );
        push(&agent, "boss", "all", "FREEZE now");
        agent.wait_log("FREEZE from boss (seq 2 from boss): no new round", 10);
        std::fs::remove_file(agent.root().join("STOP")).unwrap();
        agent.wait_log("pause: FREEZE from boss", 10);
        no_session_for(&agent, 1000);
        term(&child);
        assert!(child.wait().unwrap().success());
        let inbox = std::fs::read_dir(agent.root().join("inbox.d"))
            .unwrap()
            .map(|e| read(&e.unwrap().path()))
            .collect::<String>();
        assert!(inbox.contains("HOLD everything"), "{inbox}");
    }

    /// Start a session that hangs; answer the loop, the tool pid and the
    /// pid of the process that the tool started.
    fn hanging(agent: &Agent) -> (Started, String, String) {
        let child = agent.spawn(&[], "hang");
        let (tool, sleeper) = agent.session_pids();
        (child, tool, sleeper)
    }

    #[test]
    fn sigkill_of_the_loop_ends_the_session_and_its_processes() {
        // A crash, an OOM kill or a SIGKILL gives the loop no time to end
        // the session; launchd does not end a different process group.
        let agent = Agent::new("claude", &[]);
        let (mut child, tool, sleeper) = hanging(&agent);
        signal(&child, "KILL");
        child.wait().unwrap();
        wait_for("the session processes ended", || {
            !alive(&tool) && !alive(&sleeper)
        });
    }

    #[test]
    fn sighup_ends_the_loop_and_the_session_as_sigterm_does() {
        let agent = Agent::new("codex", &[]);
        let (mut child, tool, sleeper) = hanging(&agent);
        signal(&child, "HUP");
        let status = child.wait().unwrap();
        assert!(status.success(), "{status:?}\n{}", agent.log());
        wait_for("the session processes ended", || {
            !alive(&tool) && !alive(&sleeper)
        });
        let log = agent.log();
        assert!(
            log.contains("exit stopped") && log.contains("end: SIGHUP"),
            "{log}"
        );
    }

    #[test]
    fn a_monitor_more_than_1000_messages_behind_jumps_forward_with_a_log_line() {
        let agent = Agent::new("claude", &[]);
        std::fs::write(agent.root().join("STOP"), "x\n").unwrap();
        // The first start sets the cursor at the newest message (none yet).
        let mut child = agent.spawn(&[], "ok");
        subscribed(&agent);
        term(&child);
        assert!(child.wait().unwrap().success());
        let broker = &agent.f.broker;
        broker.state.max_backlog.store(1000, Ordering::SeqCst);
        for n in 0..1200 {
            broker.push("noise", "all", &format!("STATUS {n}"));
        }
        push(&agent, "lead", ME, "ORDER after the gap");
        let mut child = agent.spawn(&[], "ok");
        agent.wait_log("monitor: skipped the messages 1 to 701 unread", 15);
        agent.wait_log("inbox: seq 1201 from lead", 15);
        term(&child);
        assert!(child.wait().unwrap().success());
    }
}
