//! The session settings of `coor agent run` (NeoTech/agent-swarm#468): MODEL, TOOL_ENV_FILE and FOCUS_FILE reach the session, the log shows the model and no value of the tool environment, a bad file is a preflight error, and init --check and soak report them.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;

    use std::path::PathBuf;

    use coor::agent::env_file::AgentEnv;

    use super::common::agent_run::{term, Agent};
    use super::common::run;

    /// A value of the tool environment that must never leave the session.
    const SECRET: &str = "fake-local-server-secret-468";
    const FOCUS: &str = "Work only on the documentation issues.";

    /// A claude agent with MODEL, a TOOL_ENV_FILE (mode 600) in the agent
    /// folder and a FOCUS_FILE, as the "How to test" of #468.
    fn agent_with_settings() -> Agent {
        let agent = Agent::new("claude", &[]);
        let root = agent.root();
        let env = root.join("tool.env");
        std::fs::write(
            &env,
            format!("ANTHROPIC_BASE_URL=http://127.0.0.1:8000\nANTHROPIC_AUTH_TOKEN={SECRET}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(root.join("focus.md"), format!("{FOCUS}\n")).unwrap();
        agent.set_env(&[
            ("MODEL", "qwen4"),
            ("TOOL_ENV_FILE", "tool.env"),
            ("FOCUS_FILE", "focus.md"),
        ]);
        agent
    }

    /// Each file that the loop or the session wrote, and each output.
    fn assert_no_secret(agent: &Agent, outputs: &[&str]) {
        for text in outputs {
            assert!(!text.contains(SECRET), "the value is in the output");
        }
        let root = agent.root();
        let mut files = vec![root.join("loop.log")];
        for dir in [root.join("runs"), agent.fake.clone()] {
            files.extend(std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()));
        }
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            assert!(!text.contains(SECRET), "the value is in {}", file.display());
        }
    }

    #[test]
    fn model_tool_env_and_focus_reach_the_session_and_no_value_is_logged() {
        let agent = agent_with_settings();
        let ran = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(ran.code, Some(0), "{}\n{}", ran.stderr, agent.log());
        let calls = agent.calls();
        assert_eq!(calls.len(), 1);
        let call = &calls[0];
        let args: Vec<&str> = call
            .lines()
            .filter_map(|l| l.strip_prefix("arg="))
            .collect();
        assert!(
            args.windows(2).any(|w| w == ["--model", "qwen4"]),
            "{args:?}"
        );
        // The tool gets the variables of TOOL_ENV_FILE.
        assert!(
            call.contains("env=ANTHROPIC_BASE_URL=http://127.0.0.1:8000\n"),
            "{call}"
        );
        assert!(
            call.contains("env=ANTHROPIC_AUTH_TOKEN=<hidden>\n"),
            "{call}"
        );
        // The focus text is after the coor startup text, under its heading.
        let prompt = call
            .split("arg=")
            .find(|a| a.contains("You are the headless agent"))
            .expect("no startup prompt");
        let heading = prompt
            .find("## Standing instructions of the owner (FOCUS_FILE)")
            .expect("no focus heading");
        let focus = prompt.find(FOCUS).expect("no focus text");
        assert!(heading < focus && prompt.find("RESULT:").unwrap() < heading);
        // The session log line names the model and the keys, not the values.
        let log = agent.log();
        let start = log.lines().find(|l| l.contains("session start")).unwrap();
        assert!(start.contains("claude model qwen4 level"), "{start}");
        assert!(
            start.contains("(ANTHROPIC_AUTH_TOKEN, ANTHROPIC_BASE_URL)"),
            "{start}"
        );
        assert!(start.contains("focus from "), "{start}");
        let session = agent.sessions();
        assert_eq!(session[0].split('\t').nth(2), Some("qwen4"));
        assert_no_secret(&agent, &[&ran.stdout, &ran.stderr]);
        agent.assert_no_token(&[&ran.stdout, &ran.stderr]);

        // soak shows the model of the sessions.
        let soak = run::coor(
            &agent.f.source,
            &[
                "agent",
                "soak",
                "bot",
                "--hours",
                "1",
                "--agents-dir",
                agent.root().parent().unwrap().to_str().unwrap(),
            ],
        );
        assert!(
            soak.stdout
                .contains("models in the window: qwen4 1 session\n"),
            "{}\n{}",
            soak.stdout,
            soak.stderr
        );

        // init --check reports the three settings and no value.
        let check = agent.f.init(&["bot", "--check"], None);
        for want in [
            "setting: MODEL qwen4: the model of each claude session",
            "setting: TOOL_ENV_FILE ",
            "2 variables for the claude environment only (ANTHROPIC_AUTH_TOKEN, ANTHROPIC_BASE_URL)",
            "setting: FOCUS_FILE ",
        ] {
            assert!(check.stdout.contains(want), "{want}\n{}", check.stdout);
        }
        assert!(!check.stdout.contains(SECRET) && !check.stderr.contains(SECRET));
    }

    #[test]
    fn a_missing_or_bad_file_refuses_the_start_and_is_a_check_problem() {
        let agent = agent_with_settings();
        let root = agent.root();
        std::fs::remove_file(root.join("focus.md")).unwrap();
        let ran = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(ran.code, Some(2), "{}", ran.stderr);
        assert!(
            ran.stderr.contains("FOCUS_FILE") && ran.stderr.contains("does not exist"),
            "{}",
            ran.stderr
        );
        let check = agent.f.init(&["bot", "--check"], None);
        assert_eq!(check.code, Some(1), "{}", check.stdout);
        assert!(
            check.stdout.contains("0 differences and 1 setting problem"),
            "{}",
            check.stdout
        );
        // Without --check, a setting problem is shown but is not a change.
        let plain = agent.f.init(&["bot"], None);
        assert!(
            plain.stdout.contains("setting: FOCUS_FILE ")
                && plain.stdout.contains("agent bot: nothing to change"),
            "{}",
            plain.stdout
        );

        std::fs::write(root.join("focus.md"), FOCUS).unwrap();
        let env = root.join("tool.env");
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o644)).unwrap();
        let ran = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(ran.code, Some(2), "{}", ran.stderr);
        assert!(ran.stderr.contains("chmod 600"), "{}", ran.stderr);
        assert!(agent.calls().is_empty() && agent.sessions().is_empty());
        assert_no_secret(&agent, &[&ran.stdout, &ran.stderr]);
    }

    #[test]
    fn a_focus_file_that_goes_away_is_a_preflight_wait_before_the_next_round() {
        let agent = agent_with_settings();
        let mut child = agent.spawn(&[], "ok");
        agent.wait_log("session end", 20);
        std::fs::remove_file(agent.root().join("focus.md")).unwrap();
        agent.wait_log("preflight WAIT FOCUS_FILE ", 20);
        let sessions = agent.sessions().len();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert_eq!(
            agent.sessions().len(),
            sessions,
            "a round ran with no focus"
        );
        assert!(agent.log().contains("the file does not exist: next try in"));
        term(&child);
        assert!(child.wait().unwrap().success());
        assert_no_secret(&agent, &[]);
    }

    /// Issue #579: a new codex folder has no session file before its first
    /// session, so the loop starts that session.
    #[test]
    fn a_new_codex_folder_gets_its_first_session() {
        let agent = codex_with_preflight();
        let mut child = agent.spawn(&["--rounds", "1"], "ok");
        agent.wait_log("the usage of codex is not known yet", 30);
        agent.wait_log("done: 1 sessions", 30);
        assert!(child.wait().unwrap().success());
        assert_eq!(agent.calls().len(), 1);
    }

    /// A codex agent with preflight on and no host limits.
    fn codex_with_preflight() -> Agent {
        let agent = Agent::new("codex", &[("PREFLIGHT", "on")]);
        let config = agent.root().join("coor/config.toml");
        let mut text = std::fs::read_to_string(&config).unwrap();
        text.push_str(
            "\n[preflight]\nmin_disk_gb = 0\nmax_load = 1e9\nmin_memory_mb = 0\nmax_swap_percent = 100\n",
        );
        std::fs::write(&config, text).unwrap();
        agent
    }

    /// Issue #579: the session runs in the clone, so a relative
    /// TOOL_CONFIG_DIR starts in the clone for the usage check too. An empty
    /// folder at the same place from the launch folder does not count.
    #[test]
    fn a_relative_login_folder_is_checked_in_the_clone() {
        let agent = codex_with_preflight();
        let env = AgentEnv::read(&agent.root().join("agent.env"))
            .unwrap()
            .unwrap();
        let clone = PathBuf::from(env.get("CLONE").unwrap());
        let login = clone.parent().unwrap().join("login");
        std::fs::create_dir_all(login.join("sessions/2026/12/22")).unwrap();
        std::fs::write(login.join("auth.json"), "{}").unwrap();
        std::fs::write(
            login.join("sessions/2026/12/22/a.jsonl"),
            "{\"type\":\"x\"}\n",
        )
        .unwrap();
        agent.set_env(&[("TOOL_CONFIG_DIR", "../login")]);
        let launch = agent.root().join("launch/here");
        std::fs::create_dir_all(&launch).unwrap();
        std::fs::create_dir_all(agent.root().join("launch/login")).unwrap();
        let mut child = agent
            .command(&["--rounds", "1"], "ok")
            .current_dir(&launch)
            .spawn()
            .unwrap();
        agent.wait_log("preflight WAIT ", 30);
        term(&child);
        assert!(child.wait().unwrap().success());
        let log = agent.log();
        assert!(log.contains("no rate_limits"), "{log}");
        assert!(!log.contains("not known yet"), "{log}");
        assert!(agent.calls().is_empty(), "a session started");
    }

    /// A codex session gets the folders that it writes, and none of them
    /// holds a file that the loop reads. The coor commands of a round still
    /// keep their files.
    #[test]
    fn a_codex_session_writes_its_own_folders_only() {
        let agent = Agent::new("codex", &[]);
        let root = agent.root();
        let coor = root.join("coor");
        std::fs::write(coor.join("digest-mine.json"), "{\"version\":1,\"runs\":{}}").unwrap();
        let ran = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(ran.code, Some(0), "{}\n{}", ran.stderr, agent.log());
        let calls = agent.calls();
        let roots = calls[0]
            .lines()
            .find_map(|l| l.strip_prefix("arg=sandbox_workspace_write.writable_roots="))
            .expect("no writable folders");
        let roots: Vec<PathBuf> = serde_json::from_str(roots).unwrap();
        for kept in [
            "agent.env",
            "holds.json",
            "STOP",
            "runs/preflight.out",
            "inbox.d/new.jsonl",
            "coor/config.toml",
            "coor/credentials",
        ] {
            let file = root.join(kept);
            assert!(
                !roots.iter().any(|r| file.starts_with(r)),
                "{kept}: {roots:?}"
            );
        }
        for needed in ["coor/outbox", "coor/state"] {
            assert!(roots.contains(&root.join(needed)), "{needed}: {roots:?}");
            assert!(root.join(needed).is_dir(), "{needed}");
        }
        assert!(coor.join("state/digest-mine.json").is_file());
        assert!(agent.sessions()[0].contains("RESULT: DONE fake codex"));
    }

    /// With only the folders of the session open for a write, the coor
    /// commands of a round work: a send and a status keep their files there.
    #[test]
    fn the_round_commands_need_only_the_session_folders() {
        let agent = Agent::new("codex", &[]);
        let ran = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(ran.code, Some(0), "{}\n{}", ran.stderr, agent.log());
        let coor = agent.root().join("coor");
        let mode =
            |bits| std::fs::set_permissions(&coor, std::fs::Permissions::from_mode(bits)).unwrap();
        mode(0o500);
        let log = agent.root().join("loop.log").display().to_string();
        let runs: Vec<_> = [
            &["send", "--to", "all", "hello"][..],
            &["status", "set", "session", "--watch", &log],
            &["status", "clear"],
        ]
        .iter()
        .map(|args| run::coor(&coor, args))
        .collect();
        mode(0o700);
        for ran in runs {
            assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
        }
    }

    /// A file of agent.env in the clone is refused at the start.
    #[test]
    fn a_login_folder_in_the_clone_is_refused_for_codex() {
        let agent = Agent::new("codex", &[]);
        let env = AgentEnv::read(&agent.root().join("agent.env"))
            .unwrap()
            .unwrap();
        let login = PathBuf::from(env.get("CLONE").unwrap()).join("login");
        std::fs::create_dir_all(&login).unwrap();
        std::fs::write(login.join("auth.json"), "{}").unwrap();
        agent.set_env(&[("TOOL_CONFIG_DIR", "login")]);
        let ran = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(ran.code, Some(2), "{}", ran.stderr);
        assert!(ran.stderr.contains("the login folder"), "{}", ran.stderr);
        assert!(agent.calls().is_empty(), "a session started");
    }

    /// The session gets TMPDIR of TOOL_ENV_FILE and writes there, so a folder
    /// that holds the agent is refused at the start.
    #[test]
    fn a_temporary_folder_that_holds_the_agent_is_refused_for_codex() {
        let agent = Agent::new("codex", &[("TOOL_ENV_FILE", "tool.env")]);
        let root = agent.root();
        let file = root.join("tool.env");
        std::fs::write(&file, format!("TMPDIR={}\n", root.display())).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let ran = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(ran.code, Some(2), "{}", ran.stderr);
        assert!(ran.stderr.contains("the clone "), "{}", ran.stderr);
        assert!(agent.calls().is_empty(), "a session started");
    }
}
