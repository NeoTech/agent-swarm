//! `coor join --interactive` of NeoTech/agent-swarm#496 on a pseudo-terminal (tests/common/answer_prompts.py): the questions read the stdin of the command, and the hand-over to `coor agent new --interactive` reads the same stdin. No broker answers (a closed port), no GitHub sign-in, no agent tool on PATH.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use super::common::unique;

    /// A closed port: each request fails at once.
    const BROKER: &str = "https://127.0.0.1:9";
    const TOKEN: &str = "coor-test-token-496-never-shown";

    struct Scratch {
        root: PathBuf,
    }

    impl Scratch {
        fn new() -> Scratch {
            let root = std::env::temp_dir().join(format!("coor-join-pty-{}", unique()));
            for dir in ["home", "project", "bin"] {
                std::fs::create_dir_all(root.join(dir)).unwrap();
            }
            // Only these programs are on PATH. Each one leaves a marker
            // file when it runs: a join must start none of them (#496).
            let marker = root.join("ran");
            for name in ["claude", "codex", "git", "tmux"] {
                let file = root.join("bin").join(name);
                let script = format!("#!/bin/sh\necho {name} >> '{}'\n", marker.display());
                std::fs::write(&file, script).unwrap();
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            Scratch { root }
        }

        fn settings(&self) -> PathBuf {
            self.root.join("home/.coor")
        }

        fn no_tool_ran(&self) {
            let ran = std::fs::read_to_string(self.root.join("ran")).unwrap_or_default();
            assert!(ran.is_empty(), "a program ran: {ran}");
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn python() -> PathBuf {
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path)
            .map(|dir| dir.join("python3"))
            .find(|file| file.is_file())
            .expect("python3 on PATH")
    }

    /// Run `coor join <args>` on a pseudo-terminal and type `answers`.
    /// Gives the exit code and the terminal text.
    fn interactive_with_env(
        s: &Scratch,
        args: &[&str],
        answers: &[(&str, &str)],
        extra_env: &[(&str, &str)],
    ) -> (Option<i32>, String) {
        let pairs: Vec<[&str; 2]> = answers.iter().map(|(q, a)| [*q, *a]).collect();
        let mut cmd = std::process::Command::new(python());
        cmd.arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/common/answer_prompts.py"
        ))
        .arg(env!("CARGO_BIN_EXE_coor"))
        .arg(serde_json::to_string(&pairs).unwrap())
        .arg("join")
        .args(args)
        .current_dir(s.root.join("project"))
        .env_clear()
        .env("PATH", s.root.join("bin"))
        .env("HOME", s.root.join("home"))
        .env("HOSTNAME", "Test-Host");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let out = cmd.output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    }

    fn interactive(s: &Scratch, args: &[&str], answers: &[(&str, &str)]) -> (Option<i32>, String) {
        interactive_with_env(s, args, answers, &[])
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .map(|items| {
                items
                    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    #[test]
    fn the_questions_are_answered_on_a_terminal_and_no_writes_nothing() {
        let s = Scratch::new();
        let (code, text) = interactive(
            &s,
            &["--interactive", "--worker-url", BROKER],
            &[
                ("Repository of the team", "example/repo"),
                ("Settings folder", ""),
                ("Agent name suffix", "bot"),
                ("Role limit", "worker"),
                ("Host label (--host-label", "lab-1"),
                ("Write these settings?", "no"),
            ],
        );
        assert_eq!(code, Some(1), "{text}");
        assert!(
            text.contains("tools: found claude codex tmux git; not found gh"),
            "{text}"
        );
        assert!(text.contains("version: coor "), "{text}");
        assert!(
            text.contains("GitHub sign-in (agent name suffix bot, role worker)"),
            "{text}"
        );
        assert!(text.contains("set lab-1"), "{text}");
        assert!(
            text.contains("join: not confirmed; nothing changed"),
            "{text}"
        );
        assert!(!s.settings().exists(), "{text}");
        assert!(files(&s.root.join("project")).is_empty());
        s.no_tool_ran();
    }

    #[test]
    fn a_stored_token_is_kept_no_tool_starts_and_agent_new_gets_the_chosen_settings() {
        let s = Scratch::new();
        // Not the default folder: the hand-over must get this one (#496).
        let home = s.root.join("home/team-settings");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(
            home.join("config.toml"),
            format!(
                "worker_url = \"{BROKER}\"\nchannel = \"example/repo\"\nagent_id = \"gh-1.me\"\n"
            ),
        )
        .unwrap();
        let credentials = home.join("credentials");
        std::fs::write(&credentials, format!("token = \"{TOKEN}\"\n")).unwrap();
        std::fs::set_permissions(&credentials, std::fs::Permissions::from_mode(0o600)).unwrap();
        let (code, text) = interactive(
            &s,
            &["example/repo", "--interactive", "--worker-url", BROKER],
            &[
                ("Settings folder", "~/team-settings"),
                ("Sign in with GitHub again", "no"),
                ("Host label (--host-label", ""),
                ("Write these settings?", "yes"),
                ("Name of the first agent", "bot"),
                ("Kind of agent", "wrap"),
                ("Tool of the agent", "codex"),
                ("Senders whose", ""),
                ("Write these settings?", "no"),
            ],
        );
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains("the stored token; no sign-in"), "{text}");
        assert!(
            text.contains("Connected to example/repo as gh-1.me (stored token)"),
            "{text}"
        );
        assert!(text.contains("preflight: "), "{text}");
        assert!(
            text.contains("doctor: FAILED"),
            "the broker does not answer: {text}"
        );
        assert!(
            text.contains("join: coor agent new bot --interactive"),
            "{text}"
        );
        assert!(
            text.contains("coor agent new bot:"),
            "the summary of agent new: {text}"
        );
        assert!(
            text.contains("agent bot: not confirmed; nothing changed"),
            "{text}"
        );
        assert!(!text.contains(TOKEN), "{text}");
        assert!(
            !text.contains("Channel of the agent"),
            "agent new got the joined settings: {text}"
        );
        assert_eq!(text.matches("preflight:").count(), 1, "{text}");
        s.no_tool_ran();
        let written = files(&home);
        assert!(
            !written.iter().any(|f| f.starts_with("host-usage")),
            "{written:?}"
        );
        assert!(!s.settings().exists());
        assert!(!s.root.join("home/agents/bot").exists());
        assert!(s
            .root
            .join("project/.claude/skills/coor/SKILL.md")
            .is_file());
    }

    #[test]
    fn join_runs_no_planted_claude_gh_or_configured_binary_on_real_path() {
        let s = Scratch::new();
        let marker = s.root.join("ran");
        for name in ["gh", "probe-binary"] {
            let file = s.root.join("bin").join(name);
            let script = format!("#!/bin/sh\necho {name} >> '{}'\n", marker.display());
            std::fs::write(&file, script).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let home = s.root.join("home/team-settings");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(
            home.join("config.toml"),
            format!(
                "worker_url = \"{BROKER}\"\nchannel = \"example/repo\"\nagent_id = \"gh-1.me\"\n\
                 [preflight]\nbinaries = [\"{}\"]\ngh_login = true\n",
                s.root.join("bin/probe-binary").display()
            ),
        )
        .unwrap();
        let credentials = home.join("credentials");
        std::fs::write(&credentials, format!("token = \"{TOKEN}\"\n")).unwrap();
        std::fs::set_permissions(&credentials, std::fs::Permissions::from_mode(0o600)).unwrap();
        let (code, text) = interactive_with_env(
            &s,
            &["example/repo", "--interactive", "--worker-url", BROKER],
            &[
                ("Settings folder", "~/team-settings"),
                ("Sign in with GitHub again", "no"),
                ("Host label (--host-label", ""),
                ("Write these settings?", "yes"),
                ("Name of the first agent", ""),
            ],
            &[("CLAUDECODE", "1")],
        );
        assert_eq!(code, Some(1), "{text}");
        assert!(
            text.contains("tools: found claude codex tmux git gh"),
            "{text}"
        );
        assert!(text.contains("preflight: "), "{text}");
        s.no_tool_ran();
    }
}
