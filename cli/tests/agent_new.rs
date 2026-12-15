//! `coor agent new` and `coor agent list` of NeoTech/agent-swarm#497 against the local test broker and a local bare git repository.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use super::common::agent::{mode, snapshot, Fixture};
    use super::common::run;

    /// Run `coor agent <words>` as the fixture runs `agent init`. The tool
    /// is codex in each test: its preflight starts no program.
    fn agent(f: &Fixture, words: &[&str]) -> run::Run {
        let mut command = run::coor_command(&f.source, &["agent"]);
        command
            .args(words)
            .env("HOME", &f.link)
            .env("HOSTNAME", "Test-Host")
            .env_remove("CODEX_HOME")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_SANDBOX")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("CLAUDECODE")
            .env_remove("XDG_CONFIG_HOME");
        run::finish(command.spawn().unwrap())
    }

    fn token_file(f: &Fixture) -> PathBuf {
        let path = f.tmp.join("issued");
        std::fs::write(&path, format!("token = \"{}\"\n", f.broker.token())).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        path
    }

    fn wrap_first(f: &Fixture) -> run::Run {
        let file = token_file(f);
        agent(
            f,
            &[
                "new",
                "bot",
                "--mode",
                "wrap",
                "--tool",
                "codex",
                "--token-file",
                file.to_str().unwrap(),
                "--git-base",
                &f.git_base,
                "--direct-from",
                "boss",
                "--",
                "--model",
                "gpt x",
            ],
        )
    }

    /// The files that a second run must not change. The usage record of a
    /// preflight is runtime state, not a setting.
    fn settings_of(root: &Path) -> Vec<(PathBuf, u32, Vec<u8>)> {
        let mut files = snapshot(root);
        files.retain(|(path, _, _)| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            !name.starts_with("host-usage-")
        });
        files
    }

    #[test]
    fn wrap_makes_a_private_folder_a_wrap_table_and_a_start_script() {
        let f = Fixture::new();
        let first = wrap_first(&f);
        assert_eq!(first.code, Some(0), "{}\n{}", first.stdout, first.stderr);
        let token = f.broker.token();
        assert!(!first.stdout.contains(token) && !first.stderr.contains(token));

        let root = f.root();
        let coor = root.join("coor");
        let clone = root.join("Camcraft");
        assert_eq!(mode(&coor), 0o700);
        assert_eq!(mode(&coor.join("credentials")), 0o600);
        assert_eq!(mode(&root.join("start.sh")), 0o700);
        assert_eq!(mode(&root.join("wrap.env")), 0o600);
        assert!(clone.join(".git").exists());
        assert!(clone.join(".claude/skills/coor/SKILL.md").is_file());
        assert!(!root.join("agent.env").exists(), "no headless loop");

        // The reader of coor wrap takes the table.
        let config = coor::wrap::config::load(&coor).unwrap();
        assert_eq!(config.direct_from, ["boss"]);
        assert!(config.nudge);
        let text = std::fs::read_to_string(coor.join("config.toml")).unwrap();
        assert!(text.contains("agent_id = \"sender-from-token\""), "{text}");
        assert!(
            !text.contains("nudge") && !text.contains("quiet_limit"),
            "{text}"
        );
        assert!(!text.contains(token));

        let start = std::fs::read_to_string(root.join("start.sh")).unwrap();
        let line = format!(
            "COOR_HOME={} coor wrap --tool codex -- codex --model 'gpt x'",
            coor.display()
        );
        assert!(
            start.contains(&format!("cd {} || exit 1\n", clone.display())),
            "{start}"
        );
        assert!(start.contains(&line), "{start}");
        assert!(first.stdout.contains(&line), "{}", first.stdout);
        assert!(first.stdout.contains("doctor: "), "{}", first.stdout);
        assert!(
            first.stdout.contains("no profile for codex"),
            "{}",
            first.stdout
        );
        assert!(!first.stdout.contains("dangerously"), "{}", first.stdout);

        // A second run with only the name changes nothing.
        let before = settings_of(&root);
        let second = agent(&f, &["new", "bot"]);
        assert_eq!(second.code, Some(0), "{}\n{}", second.stdout, second.stderr);
        assert!(
            second.stdout.contains("agent bot: nothing to change"),
            "{}",
            second.stdout
        );
        assert!(
            second.stdout.contains(&line),
            "the tool words stay: {}",
            second.stdout
        );
        assert_eq!(settings_of(&root), before);

        // --check reports and writes nothing; a run repairs the modes.
        let clean = agent(&f, &["new", "bot", "--check"]);
        assert_eq!(clean.code, Some(0), "{}\n{}", clean.stdout, clean.stderr);
        assert!(
            clean.stdout.contains("agent bot: no drift"),
            "{}",
            clean.stdout
        );
        for (path, bad) in [
            (coor.join("credentials"), 0o644),
            (root.join("start.sh"), 0o755),
        ] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(bad)).unwrap();
        }
        let drift = settings_of(&root);
        let check = agent(&f, &["new", "bot", "--check"]);
        assert_eq!(check.code, Some(1), "{}\n{}", check.stdout, check.stderr);
        assert!(
            check.stdout.contains("credentials from 644 to 600"),
            "{}",
            check.stdout
        );
        assert!(
            check.stdout.contains("start.sh from 755 to 700"),
            "{}",
            check.stdout
        );
        assert_eq!(settings_of(&root), drift, "--check writes nothing");
        let repair = agent(&f, &["new", "bot"]);
        assert_eq!(repair.code, Some(0), "{}\n{}", repair.stdout, repair.stderr);
        assert_eq!(mode(&coor.join("credentials")), 0o600);
        assert_eq!(mode(&root.join("start.sh")), 0o700);
    }

    #[test]
    fn a_differing_skill_file_is_kept_without_force() {
        let f = Fixture::new();
        let work = f.tmp.join("work");
        let skill = work.join(".claude/skills/coor/SKILL.md");
        std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
        std::fs::write(&skill, "my own skill\n").unwrap();
        let file = token_file(&f);
        let base = [
            "new",
            "bot",
            "--mode",
            "wrap",
            "--tool",
            "grok",
            "--token-file",
            file.to_str().unwrap(),
            "--workdir",
            work.to_str().unwrap(),
        ];
        let run = agent(&f, &base);
        assert_eq!(run.code, Some(0), "{}\n{}", run.stdout, run.stderr);
        assert!(
            run.stdout
                .contains("differs from the skill of this coor; kept"),
            "{}",
            run.stdout
        );
        assert_eq!(std::fs::read_to_string(&skill).unwrap(), "my own skill\n");
        // --workdir: no clone in the agent folder.
        assert!(!f.root().join("Camcraft").exists());
        let forced = agent(&f, &["new", "bot", "--force"]);
        assert_eq!(forced.code, Some(0), "{}\n{}", forced.stdout, forced.stderr);
        assert_ne!(std::fs::read_to_string(&skill).unwrap(), "my own skill\n");
    }

    #[test]
    fn an_agent_id_with_a_live_stream_is_refused_before_a_write() {
        let f = Fixture::new();
        *f.broker.state.presence.lock().unwrap() = Some(serde_json::json!([{
            "agent_id": "sender-from-token",
            "role": "worker",
            "connected_at": "2026-11-30T00:00:00.000Z",
            "last_seen": "2026-11-30T00:05:00.000Z",
            "streams": 1,
            "stale": false,
            "state": "live"
        }]));
        let first = wrap_first(&f);
        assert_eq!(first.code, Some(2), "{}\n{}", first.stdout, first.stderr);
        assert!(
            first.stderr.contains("has a live stream"),
            "{}",
            first.stderr
        );
        assert!(!f.root().join("coor/credentials").exists());
        assert!(!f.root().join("coor/config.toml").exists());
    }

    #[test]
    fn headless_goes_through_init_and_list_shows_both_kinds() {
        let f = Fixture::new();
        let file = token_file(&f);
        let run = agent(
            &f,
            &[
                "new",
                "bot",
                "--mode",
                "headless",
                "--tool",
                "codex",
                "--token-file",
                file.to_str().unwrap(),
                "--git-base",
                &f.git_base,
            ],
        );
        assert_eq!(run.code, Some(0), "{}\n{}", run.stdout, run.stderr);
        // The report lines of coor agent init.
        assert!(
            run.stdout.contains("init: make the folder"),
            "{}",
            run.stdout
        );
        assert!(
            run.stdout.contains("next: coor agent service install bot"),
            "{}",
            run.stdout
        );
        let env = std::fs::read_to_string(f.root().join("agent.env")).unwrap();
        assert!(
            env.contains("TOOL=codex\n") && env.contains("SLEEP_S=60\n"),
            "{env}"
        );
        // coor agent init sees the same folder as correct.
        let init = agent(&f, &["init", "bot", "--check"]);
        assert_eq!(init.code, Some(0), "{}\n{}", init.stdout, init.stderr);
        // A wrap run on a headless folder is refused.
        let wrong = agent(&f, &["new", "bot", "--mode", "wrap"]);
        assert_eq!(wrong.code, Some(2), "{}", wrong.stderr);

        let work = f.tmp.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let mut helper = vec![
            "new",
            "helper",
            "--mode",
            "wrap",
            "--tool",
            "codex",
            "--token-file",
            file.to_str().unwrap(),
            "--workdir",
            work.to_str().unwrap(),
        ];
        // The token has the id of the local agent bot: refused without --force.
        let same = agent(&f, &helper);
        assert_eq!(same.code, Some(2), "{}\n{}", same.stdout, same.stderr);
        assert!(same.stderr.contains("local agent bot"), "{}", same.stderr);
        assert!(!f
            .root()
            .with_file_name("helper")
            .join("coor/credentials")
            .exists());
        helper.push("--force");
        let other = agent(&f, &helper);
        assert_eq!(other.code, Some(0), "{}\n{}", other.stdout, other.stderr);
        // A link as the agent folder is refused: new would write the target.
        let link = f.root().with_file_name("alias");
        std::os::unix::fs::symlink(f.root().with_file_name("helper"), &link).unwrap();
        let linked = agent(&f, &["new", "alias", "--mode", "wrap", "--force"]);
        assert_eq!(linked.code, Some(2), "{}", linked.stderr);
        assert!(linked.stderr.contains("symbolic link"), "{}", linked.stderr);
        std::fs::remove_file(&link).unwrap();
        let list = agent(&f, &["list", "--json"]);
        assert_eq!(list.code, Some(0), "{}", list.stderr);
        let rows: serde_json::Value = serde_json::from_str(&list.stdout).unwrap();
        assert_eq!(rows[0]["name"], "bot");
        assert_eq!(rows[0]["mode"], "headless");
        assert_eq!(rows[0]["tool"], "codex");
        assert_eq!(rows[0]["agent_id"], "sender-from-token");
        assert_eq!(rows[0]["service"], false);
        assert_eq!(rows[0]["running"], false);
        assert_eq!(rows[1]["name"], "helper");
        assert_eq!(rows[1]["mode"], "wrap");
        let table = agent(&f, &["list"]);
        assert!(table.stdout.starts_with("NAME"), "{}", table.stdout);
        assert!(table.stdout.contains("helper"), "{}", table.stdout);
    }

    /// #500: the local id check compares the channel too. The same agent id
    /// on a different channel is a different agent: no --force needed.
    #[test]
    fn the_same_agent_id_on_a_different_channel_is_accepted() {
        let f = Fixture::new();
        let first = wrap_first(&f);
        assert_eq!(first.code, Some(0), "{}\n{}", first.stdout, first.stderr);

        let other = f.broker.add_channel("NeoTech/Other");
        let file = f.tmp.join("issued-other");
        std::fs::write(&file, format!("token = \"{}\"\n", other.token())).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let work = f.tmp.join("work-other");
        std::fs::create_dir_all(&work).unwrap();
        let second = agent(
            &f,
            &[
                "new",
                "helper",
                "--mode",
                "wrap",
                "--tool",
                "codex",
                "--channel",
                "NeoTech/Other",
                "--token-file",
                file.to_str().unwrap(),
                "--workdir",
                work.to_str().unwrap(),
            ],
        );
        assert_eq!(second.code, Some(0), "{}\n{}", second.stdout, second.stderr);
        assert!(!second.stderr.contains("local agent"), "{}", second.stderr);

        let list = agent(&f, &["list", "--json"]);
        assert_eq!(list.code, Some(0), "{}", list.stderr);
        let rows: serde_json::Value = serde_json::from_str(&list.stdout).unwrap();
        assert_eq!(rows[0]["name"], "bot");
        assert_eq!(rows[0]["channel"], "NeoTech/Camcraft");
        assert_eq!(rows[1]["name"], "helper");
        assert_eq!(rows[1]["channel"], "NeoTech/Other");
        assert_eq!(rows[0]["agent_id"], rows[1]["agent_id"]);
    }

    /// #500: GitHub names are case-insensitive. config.toml keeps the channel
    /// as the user typed it, so the same channel in a different case is the
    /// same channel: the same id is still refused.
    #[test]
    fn the_same_agent_id_on_the_same_channel_in_another_case_is_refused() {
        let f = Fixture::new();
        let first = wrap_first(&f);
        assert_eq!(first.code, Some(0), "{}\n{}", first.stdout, first.stderr);
        // The first agent typed the channel in lower case. The test broker
        // matches the channel as typed, so the new agent keeps its case.
        let config = f.root().join("coor/config.toml");
        let text = std::fs::read_to_string(&config).unwrap();
        let lower = text.replace(
            "channel = \"NeoTech/Camcraft\"",
            "channel = \"neotech/camcraft\"",
        );
        assert_ne!(lower, text, "{text}");
        std::fs::write(&config, lower).unwrap();

        let file = token_file(&f);
        let work = f.tmp.join("work-case");
        std::fs::create_dir_all(&work).unwrap();
        let second = agent(
            &f,
            &[
                "new",
                "helper",
                "--mode",
                "wrap",
                "--tool",
                "codex",
                "--channel",
                "NeoTech/Camcraft",
                "--token-file",
                file.to_str().unwrap(),
                "--workdir",
                work.to_str().unwrap(),
            ],
        );
        assert_eq!(second.code, Some(2), "{}\n{}", second.stdout, second.stderr);
        assert!(
            second.stderr.contains("local agent bot"),
            "{}",
            second.stderr
        );
        assert!(!f
            .root()
            .with_file_name("helper")
            .join("coor/credentials")
            .exists());
    }

    #[test]
    fn no_mode_without_a_terminal_names_the_flag_and_interactive_needs_a_terminal() {
        let f = Fixture::new();
        let run = agent(&f, &["new", "bot", "--tool", "codex"]);
        assert_eq!(run.code, Some(2), "{}", run.stderr);
        assert!(
            run.stderr.contains("--mode wrap|headless"),
            "{}",
            run.stderr
        );
        let run = agent(&f, &["new", "bot", "--interactive"]);
        assert_eq!(run.code, Some(2), "{}", run.stderr);
        assert!(run.stderr.contains("needs a terminal"), "{}", run.stderr);
        assert!(!f.root().exists());
    }
}
