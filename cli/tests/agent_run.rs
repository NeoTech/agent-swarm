//! `coor agent run` of NeoTech/agent-swarm#330: rounds of each tool, the refusals, the daily cap and the fast-failure stop, against the local test broker and fake tool programs.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use super::common::agent_run::{term, Agent};
    use super::common::run;

    fn arg_pairs(call: &str) -> Vec<&str> {
        call.lines()
            .filter_map(|l| l.strip_prefix("arg="))
            .collect()
    }

    /// Run `rounds` rounds and check the common record of each one.
    fn rounds(tool: &str, count: usize) -> (Agent, run::Run) {
        let agent = Agent::new(tool, &[]);
        let ran = agent.run(&["--rounds", &count.to_string()], "ok");
        assert_eq!(ran.code, Some(0), "{}\n{}", ran.stderr, agent.log());
        let sessions = agent.sessions();
        assert_eq!(sessions.len(), count, "{sessions:?}");
        for line in &sessions {
            let fields: Vec<&str> = line.split('\t').collect();
            assert_eq!(fields[1], tool);
            assert_eq!(fields[3], "0");
            assert!(fields[5].starts_with("RESULT: DONE fake"), "{line}");
        }
        let results = std::fs::read_dir(agent.root().join("runs"))
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .path()
                    .to_string_lossy()
                    .ends_with(".result.md")
            })
            .count();
        assert_eq!(results, count);
        let root = agent.root();
        for call in agent.calls() {
            // A closed stdin, the clone as the folder, the agent COOR_HOME,
            // and no COOR setting of the shell.
            assert!(call.contains("stdin=0"), "stdin is not closed");
            assert!(call.contains(&format!("cwd={}", root.join("Camcraft").display())));
            assert!(call.contains(&format!("env=COOR_HOME={}\n", root.join("coor").display())));
            assert!(
                !call.contains("env=COOR_CHANNEL="),
                "COOR_CHANNEL reached the session"
            );
            // An agy resume gives the resume text, not the startup prompt.
            let resume = call.contains("arg=--conversation");
            assert!(
                resume
                    || arg_pairs(&call)
                        .iter()
                        .any(|a| a.contains("You are the headless agent sender-from-token"))
            );
        }
        agent.assert_no_token(&[&ran.stdout, &ran.stderr]);
        (agent, ran)
    }

    #[test]
    fn a_codex_agent_runs_ten_rounds_with_one_session_each() {
        let (agent, _) = rounds("codex", 10);
        let calls = agent.calls();
        assert_eq!(calls.len(), 10);
        let args = arg_pairs(&calls[0]);
        assert_eq!(
            &args[..3],
            [
                "exec",
                "-C",
                &agent.root().join("Camcraft").display().to_string()
            ]
        );
        assert!(args
            .windows(2)
            .any(|w| w[0] == "-o" && w[1].ends_with(".result.md")));
        assert!(calls[0].contains("env=CODEX_HOME="));
        assert!(agent.log().contains("done: 10 sessions"));
    }

    #[test]
    fn a_claude_agent_runs_ten_rounds_and_releases_the_leases_that_a_session_left() {
        let (agent, _) = rounds("claude", 10);
        assert!(agent.calls()[0].contains("env=CLAUDE_CONFIG_DIR="));
        assert!(arg_pairs(&agent.calls()[0]).contains(&"acceptEdits"));
        // A lease of this agent that no session holds is released.
        let take = run::coor(&agent.root().join("coor"), &["lease", "take", "7"]);
        assert_eq!(take.code, Some(0), "{}", take.stderr);
        let ran = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        assert!(
            agent
                .log()
                .contains("released the lease issue:7 before the session"),
            "{}",
            agent.log()
        );
    }

    #[test]
    fn a_grok_agent_runs_without_api_keys_and_the_web() {
        let (agent, _) = rounds("grok", 3);
        let call = &agent.calls()[0];
        assert!(!call.contains("XAI_API_KEY"), "XAI_API_KEY reached grok");
        let args = arg_pairs(call);
        assert!(args.contains(&"--disable-web-search") && args.contains(&"--always-approve"));
    }

    /// #399: each session gets COOR_SESSION_HOME. coor refuses `coor token`
    /// with the settings folder of the agent; `coor skill show` runs.
    #[test]
    fn a_session_cannot_run_coor_token_with_the_folder_of_its_agent() {
        let agent = Agent::new("codex", &[]);
        let ran = run::finish(
            agent
                .command(&["--rounds", "1"], "ok")
                .env("FAKE_COOR", env!("CARGO_BIN_EXE_coor"))
                .spawn()
                .unwrap(),
        );
        assert_eq!(ran.code, Some(0), "{}\n{}", ran.stderr, agent.log());
        let call = &agent.calls()[0];
        let home = agent.root().join("coor");
        assert!(
            call.contains(&format!("env=COOR_SESSION_HOME={}\n", home.display())),
            "{call}"
        );
        assert!(call.contains("guard.token=2"), "{call}");
        assert!(call.contains("guard.skill=0"), "{call}");
        let why: String = std::fs::read_dir(&agent.fake)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().contains("guard.token."))
            .map(|p| std::fs::read_to_string(p).unwrap())
            .collect();
        assert!(
            why.contains("headless session") && why.contains("'coor token'"),
            "{why}"
        );
        agent.assert_no_token(&[&ran.stdout, &ran.stderr]);
    }

    #[test]
    fn an_agy_turn_without_the_result_line_is_resumed() {
        let (agent, _) = rounds("agy", 2);
        let calls = agent.calls();
        assert_eq!(calls.len(), 4, "a first turn and one resume for each round");
        assert_eq!(
            calls
                .iter()
                .filter(|c| c.contains("arg=--conversation"))
                .count(),
            2
        );
        assert!(
            agent.log().contains("1 resumes, RESULT: DONE fake agy"),
            "{}",
            agent.log()
        );
    }

    #[test]
    fn grok_daily_max_stops_new_rounds_in_the_same_utc_day() {
        let agent = Agent::new("grok", &[("DAILY_MAX", "2")]);
        let mut child = agent.spawn(&[], "ok");
        agent.wait_log("daily cap: 2 of DAILY_MAX 2", 15);
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert_eq!(agent.sessions().len(), 2);
        term(&child);
        assert!(child.wait().unwrap().success());
        agent.assert_no_token(&[]);
    }

    #[test]
    fn many_fast_failures_write_stop_and_start_no_new_session() {
        let agent = Agent::new("codex", &[]);
        let mut child = agent.spawn(&[], "fail");
        agent.wait_log("self-stop: 5 sessions in a row", 20);
        let stop = std::fs::read_to_string(agent.root().join("STOP")).unwrap();
        assert!(
            stop.contains("no RESULT line") && stop.contains("remove this file"),
            "{stop}"
        );
        agent.wait_log("pause: the STOP file", 5);
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert_eq!(agent.sessions().len(), 5);
        term(&child);
        assert!(child.wait().unwrap().success());
        agent.assert_no_token(&[]);
    }

    /// Issue #682: sessions that stop at once with a RESULT line are no fast
    /// failures. After five of them the wait grows, the status says why, and
    /// the coordinator gets one line.
    #[test]
    fn many_short_stopped_sessions_wait_longer_and_tell_the_coordinator_once() {
        let agent = Agent::new("codex", &[]);
        let state = &agent.f.broker.state;
        let lead =
            serde_json::json!({"key": "coordinator:main", "kind": "coordinator", "holder": "lead"});
        let mut table = state.leases.table.lock().unwrap();
        table.insert("coordinator:main".into(), lead);
        drop(table);
        let ran = agent.run(&["--rounds", "6"], "stopped");
        assert_eq!(ran.code, Some(0), "{}\n{}", ran.stderr, agent.log());
        let log = agent.log();
        assert!(!log.contains("4 sessions in a row stopped"), "{log}");
        assert!(log.contains("next session in 2 s"), "{log}");
        assert!(log.contains("next session in 4 s"), "{log}");
        assert!(!agent.root().join("STOP").exists());
        let posts = state.posts.lock().unwrap().clone();
        let told: Vec<_> = posts.iter().filter(|p| p["to"] == "lead").collect();
        assert_eq!(told.len(), 1, "{posts:?}");
        let body = told[0]["body"].as_str().unwrap();
        assert!(body.starts_with("STATUS: 5 sessions in a row"), "{body}");
        assert!(body.contains("RESULT: STOPPED sandbox"), "{body}");
        let statuses = state.statuses.lock().unwrap().clone();
        let shown = |s: &serde_json::Value| {
            let text = s["text"].as_str().unwrap_or("");
            s["state"] == "sleeping" && text.contains("sessions in a row stopped")
        };
        assert_eq!(statuses.iter().filter(|s| shown(s)).count(), 2);
    }

    #[test]
    fn a_missing_tool_or_login_is_refused_before_any_session() {
        let agent = Agent::new("codex", &[]);
        std::fs::remove_file(agent.bin.join("codex")).unwrap();
        let ran = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(ran.code, Some(2));
        assert!(
            ran.stderr.contains("the program codex is not on PATH"),
            "{}",
            ran.stderr
        );
        let agent = Agent::new("codex", &[]);
        std::fs::remove_file(
            std::fs::canonicalize(&agent.f.real)
                .unwrap()
                .join(".codex/auth.json"),
        )
        .unwrap();
        let ran = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(ran.code, Some(2));
        assert!(ran.stderr.contains("codex login"), "{}", ran.stderr);
        assert!(agent.calls().is_empty() && agent.sessions().is_empty());
        // A second loop of the same agent is refused.
        std::fs::write(
            std::fs::canonicalize(&agent.f.real)
                .unwrap()
                .join(".codex/auth.json"),
            "{}",
        )
        .unwrap();
        let mut first = agent.spawn(&[], "ok");
        std::fs::write(agent.root().join("STOP"), "test\n").unwrap();
        agent.wait_log("start: agent bot", 10);
        let second = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(second.code, Some(2));
        assert!(
            second.stderr.contains("one loop for each agent"),
            "{}",
            second.stderr
        );
        term(&first);
        assert!(first.wait().unwrap().success());
    }

    #[test]
    fn a_preflight_wait_starts_no_session() {
        let agent = Agent::new("codex", &[("PREFLIGHT", "on")]);
        // The disk check is the first one, so its reason shows at any load (#654).
        agent.add_config("\n[preflight]\nmin_disk_gb = 1000000000.0\n");
        let mut child = agent.spawn(&[], "ok");
        agent.wait_log("preflight WAIT low disk", 30);
        assert!(agent.calls().is_empty());
        term(&child);
        assert!(child.wait().unwrap().success());
    }

    /// #377: the usage check of the preflight reads the login folder of
    /// TOOL_CONFIG_DIR, not the default login.
    #[test]
    fn the_preflight_uses_the_login_folder_of_tool_config_dir() {
        let agent = Agent::with_preflight("claude");
        let seat = agent.f.tmp.join("seat-login");
        std::fs::create_dir_all(&seat).unwrap();
        agent.set_env(&[("TOOL_CONFIG_DIR", seat.to_str().unwrap())]);
        let mut child = agent.spawn(&[], "fail");
        // The fake `claude -p /usage` fails: the preflight waits.
        agent.wait_log("preflight WAIT", 30);
        term(&child);
        assert!(child.wait().unwrap().success());
        let want = format!("env=CLAUDE_CONFIG_DIR={}", seat.display());
        let calls = agent.calls();
        assert!(!calls.is_empty(), "the usage check did not run");
        assert!(
            calls.iter().all(|call| call.contains(&want)),
            "want {want} in each call: {calls:?}"
        );
    }

    #[test]
    fn a_preflight_error_logs_the_reason_from_its_stderr() {
        let agent = Agent::new("codex", &[("PREFLIGHT", "on")]);
        agent.add_config("\n[preflight.usage.codex]\ntimeout = 0\n");
        let mut child = agent.spawn(&[], "ok");
        agent.wait_log("preflight WAIT preflight error", 30);
        agent.wait_log("preflight stderr: coor preflight: ", 5);
        agent.wait_log("timeout must be 1 to 3600 seconds", 5);
        assert!(agent.root().join("runs/preflight.err").exists());
        assert!(agent.calls().is_empty());
        term(&child);
        assert!(child.wait().unwrap().success());
        agent.assert_no_token(&[]);
    }
}
