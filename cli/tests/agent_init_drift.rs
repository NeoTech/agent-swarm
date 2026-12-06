//! `coor agent init` drift cases of NeoTech/agent-swarm#329: a new agent under --check, a tool change, git URL rewrites and one agent.env difference.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use super::common::agent::{snapshot, Fixture};

    #[test]
    fn check_of_a_new_agent_reports_everything_and_makes_no_folder() {
        let f = Fixture::new();
        let base = f.git_base.clone();
        let check = f.init(
            &["new", "--tool", "codex", "--check", "--git-base", &base],
            None,
        );
        assert_eq!(check.code, Some(1), "{}\n{}", check.stdout, check.stderr);
        for part in ["make the folder", "write", "store the agent token", "clone"] {
            assert!(
                check.stdout.contains(part),
                "{part} not in\n{}",
                check.stdout
            );
        }
        let agents = std::fs::canonicalize(&f.real).unwrap().join("agents");
        assert!(!agents.exists(), "--check made {}", agents.display());
    }

    #[test]
    fn a_tool_change_sets_the_config_folder_of_the_new_tool() {
        let f = Fixture::new();
        assert_eq!(f.first().code, Some(0));
        let env_file = f.root().join("agent.env");
        let real = std::fs::canonicalize(&f.real).unwrap();
        let changed = f.init(&["bot", "--tool", "claude"], None);
        assert_eq!(changed.code, Some(0), "{}", changed.stderr);
        assert!(
            changed.stdout.contains("set TOOL, TOOL_CONFIG_DIR in"),
            "{}",
            changed.stdout
        );
        let env = std::fs::read_to_string(&env_file).unwrap();
        assert!(env.contains("TOOL=claude\n"), "{env}");
        let folder = format!("TOOL_CONFIG_DIR={}\n", real.join(".claude").display());
        assert!(env.contains(&folder), "{env}");

        // A folder that the user set stays while the tool stays.
        let custom = real.join("my-claude");
        let edited = env.replace(&folder, &format!("TOOL_CONFIG_DIR={}\n", custom.display()));
        std::fs::write(&env_file, edited).unwrap();
        let again = f.init(&["bot"], None);
        assert!(
            again.stdout.contains("nothing to change"),
            "{}",
            again.stdout
        );
    }

    #[test]
    fn a_git_url_rewrite_of_the_user_does_not_break_a_second_run() {
        let f = Fixture::new();
        // `url.<base>.insteadOf`: git clones from the local folder, and the
        // clone keeps the URL that init gave.
        std::fs::write(
            f.real.join(".gitconfig"),
            format!(
                "[url \"{}/\"]\n\tinsteadOf = https://mirror.test/\n",
                f.git_base
            ),
        )
        .unwrap();
        let token = format!("{}\n", f.broker.token());
        let args = [
            "bot",
            "--tool",
            "codex",
            "--token-stdin",
            "--git-base",
            "https://mirror.test",
        ];
        let first = f.init(&args, Some(token.as_bytes()));
        assert_eq!(first.code, Some(0), "{}\n{}", first.stdout, first.stderr);
        let second = f.init(&["bot"], None);
        assert_eq!(second.code, Some(0), "{}", second.stderr);
        assert!(
            second.stdout.contains("nothing to change"),
            "{}",
            second.stdout
        );
        let check = f.init(&["bot", "--check"], None);
        assert_eq!(check.code, Some(0), "{}", check.stdout);
    }

    #[test]
    fn one_agent_env_difference_is_one_drift_line() {
        let f = Fixture::new();
        assert_eq!(f.first().code, Some(0));
        let root = f.root();
        let env_file = root.join("agent.env");
        let env = std::fs::read_to_string(&env_file).unwrap();
        let without: String = env
            .lines()
            .filter(|line| !line.starts_with("HOST_LABEL="))
            .map(|line| format!("{line}\n"))
            .collect();
        std::fs::write(&env_file, without).unwrap();
        let before = snapshot(&root);
        let check = f.init(&["bot", "--check"], None);
        assert_eq!(check.code, Some(1), "{}", check.stdout);
        assert_eq!(
            check.stdout.matches("drift: ").count(),
            1,
            "{}",
            check.stdout
        );
        assert!(
            check.stdout.contains("drift: set HOST_LABEL in"),
            "{}",
            check.stdout
        );
        assert_eq!(snapshot(&root), before);
        assert_eq!(f.init(&["bot"], None).code, Some(0));
        assert!(std::fs::read_to_string(&env_file)
            .unwrap()
            .contains("HOST_LABEL=test-host\n"));
    }
}
