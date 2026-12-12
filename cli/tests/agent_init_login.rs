//! `coor agent init --token-file` and `--tool-config-dir` (NeoTech/agent-swarm#378) against the local test broker.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::common::agent::Fixture;
    use super::common::CHANNEL;

    fn credentials_file(dir: &Path, text: &str, mode: u32) -> std::path::PathBuf {
        let path = dir.join("issued");
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    #[test]
    fn a_token_file_of_token_issue_gives_the_token_and_is_never_printed() {
        let f = Fixture::new();
        let token = f.broker.token().to_string();
        let file = credentials_file(&f.tmp, &format!("token = \"{token}\"\n"), 0o600);
        let result = f.init(
            &[
                "bot",
                "--tool",
                "codex",
                "--token-file",
                file.to_str().unwrap(),
                "--git-base",
                &f.git_base,
            ],
            None,
        );
        assert_eq!(result.code, Some(0), "{}\n{}", result.stdout, result.stderr);
        assert!(!result.stdout.contains(&token) && !result.stderr.contains(&token));
        let stored = std::fs::read_to_string(f.root().join("coor/credentials")).unwrap();
        assert!(stored.contains(&token));
    }

    /// The credentials file of `coor login` (#434): `init` takes the entry of
    /// the channel, and refuses a file with entries of other channels only.
    #[test]
    fn a_token_file_of_coor_login_gives_the_token_of_the_channel() {
        let f = Fixture::new();
        let token = f.broker.token().to_string();
        let other = "coor1.other-channel-token";
        let init = |text: &str| {
            let file = credentials_file(&f.tmp, text, 0o600);
            let file = file.to_str().unwrap();
            let base = &f.git_base;
            f.init(
                &[
                    "bot",
                    "--tool",
                    "codex",
                    "--channel",
                    CHANNEL,
                    "--token-file",
                    file,
                    "--git-base",
                    base,
                ],
                None,
            )
        };
        let wrong = init(&format!("[tokens]\n\"example/other\" = \"{other}\"\n"));
        assert_eq!(wrong.code, Some(2), "{}", wrong.stderr);
        assert!(wrong.stderr.contains("no valid token"), "{}", wrong.stderr);
        assert!(!wrong.stderr.contains(other), "{}", wrong.stderr);
        assert!(!f.root().exists(), "a refused file writes nothing");

        let key = CHANNEL.to_ascii_lowercase();
        let result = init(&format!(
            "[tokens]\n\"example/other\" = \"{other}\"\n\"{key}\" = \"{token}\"\n[console_tokens]\n"
        ));
        assert_eq!(result.code, Some(0), "{}\n{}", result.stdout, result.stderr);
        assert!(!result.stdout.contains(&token) && !result.stderr.contains(&token));
        let stored = std::fs::read_to_string(f.root().join("coor/credentials")).unwrap();
        assert!(stored.contains(&token));
        assert!(!stored.contains(other), "only the token of the channel");
    }

    #[test]
    fn a_token_file_that_others_can_read_or_that_has_no_token_is_refused() {
        let f = Fixture::new();
        let token = f.broker.token().to_string();
        for (text, mode, why) in [
            (format!("token = \"{token}\"\n"), 0o644, "mode"),
            ("other = \"x\"\n".to_string(), 0o600, "no token"),
        ] {
            let file = credentials_file(&f.tmp, &text, mode);
            let result = f.init(
                &[
                    "bot",
                    "--tool",
                    "codex",
                    "--token-file",
                    file.to_str().unwrap(),
                ],
                None,
            );
            assert_ne!(result.code, Some(0), "{why}: {}", result.stderr);
            assert!(!result.stderr.contains(&token), "{why}");
            assert!(!f.root().join("coor/credentials").exists(), "{why}");
        }
        let both = f.init(
            &[
                "bot",
                "--tool",
                "codex",
                "--token-file",
                "x",
                "--token-stdin",
            ],
            Some(b"t\n"),
        );
        assert_eq!(both.code, Some(2), "{}", both.stderr);
    }

    /// A fake `claude` with this shell text.
    fn fake_program(dir: &Path, body: &str) -> std::path::PathBuf {
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let script = bin.join("claude");
        std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        bin
    }

    /// A fake `claude` that records the login folder it was started with.
    fn fake_claude(dir: &Path) -> std::path::PathBuf {
        let record = dir.join("seen-config-dir");
        let body = format!(
            "printf '%s' \"$CLAUDE_CONFIG_DIR\" > '{}'\nexit 1",
            record.display()
        );
        fake_program(dir, &body)
    }

    /// #435: a login whose `/usage` has no line that coor knows. The preflight
    /// that init prints says *usage unknown* and READY, not WAIT with a retry.
    #[test]
    fn an_unknown_usage_layout_does_not_make_the_init_preflight_wait() {
        let f = Fixture::new();
        let bin = fake_program(&f.tmp, "echo 'Plan: Team'");
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let token = format!("{}\n", f.broker.token());
        let args = [
            "bot",
            "--tool",
            "claude",
            "--token-stdin",
            "--git-base",
            &f.git_base,
        ];
        let env = [("PATH", path.as_ref())];
        let first = f.init_env(&args, Some(token.as_bytes()), &env);
        assert_eq!(first.code, Some(0), "{}\n{}", first.stdout, first.stderr);
        // Loose host limits: a busy runner must not skip the usage command.
        let config = f.root().join("coor/config.toml");
        let mut text = std::fs::read_to_string(&config).unwrap();
        text.push_str(
            "\n[preflight]\nmin_disk_gb = 0.0\nmin_memory_mb = 0\nmax_swap_percent = 100.0\nmax_load = 1000000.0\n",
        );
        std::fs::write(&config, text).unwrap();
        let second = f.init_env(&["bot"], None, &env);
        assert_eq!(second.code, Some(0), "{}\n{}", second.stdout, second.stderr);
        assert!(
            second
                .stderr
                .contains("usage unknown: no used percent line"),
            "{}",
            second.stderr
        );
        assert!(!second.stdout.contains("WAIT usage"), "{}", second.stdout);
    }

    #[test]
    fn tool_config_dir_goes_to_agent_env_and_the_preflight_uses_that_login() {
        let f = Fixture::new();
        let bin = fake_claude(&f.tmp);
        let login = f.tmp.join("second-login");
        std::fs::create_dir_all(&login).unwrap();
        let login_real = std::fs::canonicalize(&login).unwrap();
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        // The shell has another login in CLAUDE_CONFIG_DIR: init must not use it.
        let other = f.tmp.join("shell-login");
        let token = format!("{}\n", f.broker.token());
        let result = f.init_env(
            &[
                "bot",
                "--tool",
                "claude",
                "--tool-config-dir",
                login.to_str().unwrap(),
                "--token-stdin",
                "--git-base",
                &f.git_base,
            ],
            Some(token.as_bytes()),
            &[
                ("PATH", path.as_ref()),
                ("CLAUDE_CONFIG_DIR", other.as_os_str()),
            ],
        );
        assert_eq!(result.code, Some(0), "{}\n{}", result.stdout, result.stderr);
        let env = std::fs::read_to_string(f.root().join("agent.env")).unwrap();
        let line = format!("TOOL_CONFIG_DIR={}\n", login_real.display());
        assert!(env.contains(&line), "{line} not in\n{env}");
        // Loose host limits: a busy runner must not skip the usage command.
        // A second run then runs the preflight with the fake claude.
        let config = f.root().join("coor/config.toml");
        let mut text = std::fs::read_to_string(&config).unwrap();
        text.push_str(
            "\n[preflight]\nmin_disk_gb = 0.0\nmin_memory_mb = 0\nmax_swap_percent = 100.0\nmax_load = 1000000.0\n",
        );
        std::fs::write(&config, text).unwrap();
        let _ = std::fs::remove_file(f.tmp.join("seen-config-dir"));
        let second = f.init_env(
            &["bot"],
            None,
            &[
                ("PATH", path.as_ref()),
                ("CLAUDE_CONFIG_DIR", other.as_os_str()),
            ],
        );
        assert_eq!(second.code, Some(0), "{}\n{}", second.stdout, second.stderr);
        let seen = std::fs::read_to_string(f.tmp.join("seen-config-dir")).unwrap_or_else(|err| {
            panic!(
                "the usage command did not run ({err}):\n{}\n{}",
                second.stdout, second.stderr
            )
        });
        assert_eq!(seen, login_real.to_str().unwrap(), "{}", second.stdout);

        // A later run keeps the value; --check sees a different folder as drift.
        let again = f.init(&["bot", "--check"], None);
        assert_eq!(again.code, Some(0), "{}\n{}", again.stdout, again.stderr);
        let drift = f.init(
            &[
                "bot",
                "--check",
                "--tool-config-dir",
                other.to_str().unwrap(),
            ],
            None,
        );
        assert_eq!(drift.code, Some(1), "{}", drift.stdout);
        assert!(drift.stdout.contains("TOOL_CONFIG_DIR"), "{}", drift.stdout);
    }
}
