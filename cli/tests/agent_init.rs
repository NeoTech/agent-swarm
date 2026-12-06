//! `coor agent init` of NeoTech/agent-swarm#329 against the local test broker and a local bare git repository.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use super::common::agent::{mode, snapshot, Fixture};
    use super::common::run;

    #[test]
    fn init_makes_a_private_agent_with_real_paths_and_a_second_run_is_a_no_op() {
        let f = Fixture::new();
        let first = f.first();
        assert_eq!(first.code, Some(0), "{}\n{}", first.stdout, first.stderr);
        let token = f.broker.token();
        assert!(!first.stdout.contains(token) && !first.stderr.contains(token));
        assert!(first.stdout.contains("init: make the folder"));
        assert!(first.stdout.contains("agent bot: "));
        // The preflight line of the new agent.
        assert!(
            first.stdout.contains("READY") || first.stdout.contains("WAIT"),
            "{}",
            first.stdout
        );

        let root = f.root();
        let coor = root.join("coor");
        assert_eq!(mode(&coor), 0o700);
        assert_eq!(mode(&coor.join("credentials")), 0o600);
        assert!(root.join("inbox.d").is_dir() && root.join("runs").is_dir());
        assert!(root.join("Camcraft/.git").exists());
        let env = std::fs::read_to_string(root.join("agent.env")).unwrap();
        for line in [
            "AGENT=bot\n".to_string(),
            "TOOL=codex\n".into(),
            format!("COOR_HOME={}\n", coor.display()),
            format!("CLONE={}\n", root.join("Camcraft").display()),
            format!(
                "TOOL_CONFIG_DIR={}\n",
                std::fs::canonicalize(&f.real)
                    .unwrap()
                    .join(".codex")
                    .display()
            ),
            "REPO=NeoTech/Camcraft\n".into(),
            "HOST_LABEL=test-host\n".into(),
            "SLEEP_S=60\n".into(),
        ] {
            assert!(env.contains(&line), "{line} not in\n{env}");
        }
        // The symbolic link of HOME is in no written path.
        let config = std::fs::read_to_string(coor.join("config.toml")).unwrap();
        assert!(!env.contains("link-home") && !config.contains("link-home"));
        assert!(
            config.contains("agent_id = \"sender-from-token\""),
            "{config}"
        );
        assert!(!env.contains(token) && !config.contains(token));

        // coor doctor accepts the agent.
        let doctor = run::coor(&coor, &["doctor"]);
        assert_eq!(doctor.code, Some(0), "{}", doctor.stderr);

        // A second run, also with the same token, changes nothing. The usage record of the
        // preflight (#364, `host-usage-*.json`) is runtime state of each preflight, not a setting.
        let snapshot = |root: &std::path::Path| {
            let mut files = snapshot(root);
            files.retain(|(path, _, _)| {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                !name.starts_with("host-usage-")
            });
            files
        };
        let before = snapshot(&root);
        let second = f.init(&["bot"], None);
        assert_eq!(second.code, Some(0), "{}", second.stderr);
        assert!(
            second.stdout.contains("agent bot: nothing to change"),
            "{}",
            second.stdout
        );
        assert!(!second.stdout.contains("init: "));
        let again = f.init(
            &["bot", "--token-stdin"],
            Some(format!("{token}\n").as_bytes()),
        );
        assert!(
            again.stdout.contains("nothing to change"),
            "{}",
            again.stdout
        );
        assert_eq!(snapshot(&root), before);
    }

    #[test]
    fn check_reports_drift_and_writes_nothing() {
        let f = Fixture::new();
        assert_eq!(f.first().code, Some(0));
        let root = f.root();
        let clean = f.init(&["bot", "--check"], None);
        assert_eq!(clean.code, Some(0), "{}", clean.stderr);
        assert!(clean.stdout.contains("agent bot: no drift"));

        std::fs::set_permissions(root.join("coor"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        std::fs::set_permissions(
            root.join("coor/credentials"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        std::fs::remove_dir(root.join("runs")).unwrap();
        let env = std::fs::read_to_string(root.join("agent.env")).unwrap();
        std::fs::write(
            root.join("agent.env"),
            env.replace("SLEEP_S=60", "SLEEP_S=abc"),
        )
        .unwrap();
        let before = snapshot(&root);

        let check = f.init(&["bot", "--check"], None);
        assert_eq!(check.code, Some(1), "{}\n{}", check.stdout, check.stderr);
        for part in [
            "coor from 755 to 700",
            "credentials from 644 to 600",
            "runs",
            "set SLEEP_S",
        ] {
            assert!(
                check.stdout.contains(part),
                "{part} not in\n{}",
                check.stdout
            );
        }
        assert!(
            check.stdout.contains("agent bot: 4 differences"),
            "{}",
            check.stdout
        );
        assert_eq!(snapshot(&root), before, "--check wrote a file");

        let fixed = f.init(&["bot"], None);
        assert_eq!(fixed.code, Some(0), "{}", fixed.stderr);
        assert_eq!(mode(&root.join("coor")), 0o700);
        assert_eq!(mode(&root.join("coor/credentials")), 0o600);
        let after = f.init(&["bot", "--check"], None);
        assert_eq!(after.code, Some(0), "{}", after.stdout);
    }

    #[test]
    fn a_bad_token_is_refused_before_any_write() {
        let f = Fixture::new();
        let base = f.git_base.clone();
        let agents = std::fs::canonicalize(&f.real).unwrap().join("agents");
        let unknown = "coor1.0123456789abcdef.not-a-token-of-this-broker";
        for (stdin, code, words) in [
            (&b"two words\n"[..], 2, "visible ASCII"),
            (b"", 2, "stdin is empty"),
            (b"\xff\xfe-bad-utf8\n", 2, "not UTF-8"),
            (b"a\x7fb\n", 2, "visible ASCII"),
            (format!("{unknown}\n").as_bytes(), 2, "HTTP 401"),
        ] {
            let result = f.init(
                &[
                    "bad",
                    "--tool",
                    "claude",
                    "--token-stdin",
                    "--git-base",
                    &base,
                ],
                Some(stdin),
            );
            assert_eq!(result.code, Some(code), "{stdin:?}: {}", result.stderr);
            assert!(result.stderr.contains(words), "{words}: {}", result.stderr);
            assert!(!result.stderr.contains(unknown) && !result.stdout.contains(unknown));
            assert!(!agents.exists(), "init wrote {}", agents.display());
        }
    }

    #[test]
    fn an_unreachable_broker_gives_one_connection_prefix() {
        let f = Fixture::new();
        let token = format!("{}\n", f.broker.token());
        let agents = std::fs::canonicalize(&f.real).unwrap().join("agents");
        let result = f.init(
            &[
                "bot",
                "--tool",
                "codex",
                "--token-stdin",
                "--worker-url",
                "http://127.0.0.1:9",
            ],
            Some(token.as_bytes()),
        );
        assert_ne!(result.code, Some(0), "{}", result.stderr);
        assert_eq!(
            result.stderr.matches("connection failed").count(),
            1,
            "{}",
            result.stderr
        );
        assert!(!result.stderr.contains(f.broker.token()));
        assert!(!agents.exists(), "init wrote {}", agents.display());
    }

    #[test]
    fn a_failed_clone_keeps_the_reason_of_git() {
        let f = Fixture::new();
        let token = format!("{}\n", f.broker.token());
        let missing = format!("file://{}", f.tmp.join("no-such-git").display());
        let result = f.init(
            &[
                "bot",
                "--tool",
                "codex",
                "--token-stdin",
                "--git-base",
                &missing,
            ],
            Some(token.as_bytes()),
        );
        assert_eq!(result.code, Some(1), "{}", result.stderr);
        assert!(
            result.stderr.contains("git clone failed: fatal:")
                && result
                    .stderr
                    .contains("does not appear to be a git repository"),
            "{}",
            result.stderr
        );
        assert!(
            !result.stderr.contains("connection failed"),
            "{}",
            result.stderr
        );
        assert!(!result.stderr.contains(f.broker.token()));
    }

    #[test]
    fn a_fork_clones_the_fork_as_origin_with_the_repository_as_upstream() {
        let f = Fixture::new();
        let fork = f.tmp.join("git/me/Camcraft.git");
        std::fs::create_dir_all(&fork).unwrap();
        assert!(Command::new("git")
            .args(["init", "--quiet", "--bare"])
            .arg(&fork)
            .status()
            .unwrap()
            .success());
        let token = format!("{}\n", f.broker.token());
        let base = f.git_base.clone();
        let args = [
            "bot",
            "--tool",
            "codex",
            "--fork",
            "me/Camcraft",
            "--token-stdin",
            "--git-base",
            &base,
        ];
        let result = f.init(&args, Some(token.as_bytes()));
        assert_eq!(result.code, Some(0), "{}", result.stderr);
        let clone = f.root().join("Camcraft");
        let url = |name: &str| {
            let out = Command::new("git")
                .arg("-C")
                .arg(&clone)
                .args(["remote", "get-url", name])
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        assert_eq!(url("origin"), format!("{base}/me/Camcraft.git"));
        assert_eq!(url("upstream"), format!("{base}/NeoTech/Camcraft.git"));
        let second = f.init(&["bot"], None);
        assert!(
            second.stdout.contains("nothing to change"),
            "{}",
            second.stdout
        );
    }
}

#[cfg(windows)]
#[test]
fn agent_init_is_refused_on_windows() {
    let home = std::env::temp_dir();
    let result = common::run::coor(&home, &["agent", "init", "bot", "--tool", "codex"]);
    assert_eq!(result.code, Some(2));
    assert!(
        result.stderr.contains("not supported on Windows"),
        "{}",
        result.stderr
    );
}
