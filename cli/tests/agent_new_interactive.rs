//! `coor agent new --interactive` of NeoTech/agent-swarm#497 on a pseudo-terminal (tests/common/answer_prompts.py) against the local test broker: the questions read the stdin of the command.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;

    use super::common::agent::Fixture;

    /// Run `coor agent new bot --interactive ...` on a pseudo-terminal and
    /// type `answers`. Gives the exit code and the terminal text.
    fn interactive(f: &Fixture, answers: &[(&str, &str)]) -> (Option<i32>, String) {
        let file = f.tmp.join("issued");
        std::fs::write(&file, format!("token = \"{}\"\n", f.broker.token())).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let pairs: Vec<[&str; 2]> = answers.iter().map(|(q, a)| [*q, *a]).collect();
        let out = std::process::Command::new("python3")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/common/answer_prompts.py"
            ))
            .arg(env!("CARGO_BIN_EXE_coor"))
            .arg(serde_json::to_string(&pairs).unwrap())
            .args(["agent", "new", "bot", "--interactive", "--tool", "codex"])
            .arg("--token-file")
            .arg(&file)
            .args(["--git-base", &f.git_base])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &f.link)
            .env("COOR_HOME", &f.source)
            .env("HOSTNAME", "Test-Host")
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    }

    #[test]
    fn the_questions_are_answered_on_a_terminal_and_no_writes_nothing() {
        let f = Fixture::new();
        let (code, text) = interactive(
            &f,
            &[
                ("Kind of agent", "wrap"),
                ("Senders whose", "boss"),
                ("Write these settings?", "no"),
            ],
        );
        assert_eq!(code, Some(1), "{text}");
        assert!(
            !text.contains("Tool of the agent"),
            "the flag gave it: {text}"
        );
        assert!(text.contains("direct_from"), "the summary: {text}");
        assert!(text.contains("the file "), "the token source: {text}");
        assert!(!text.contains(f.broker.token()), "{text}");
        assert!(text.contains("not confirmed; nothing changed"), "{text}");
        assert!(!f.root().exists());
    }

    #[test]
    fn yes_makes_the_agent() {
        let f = Fixture::new();
        let (code, text) = interactive(
            &f,
            &[
                ("Kind of agent", "wrap"),
                ("Senders whose", ""),
                ("Write these settings?", "yes"),
            ],
        );
        assert_eq!(code, Some(0), "{text}");
        assert!(!text.contains(f.broker.token()), "{text}");
        assert!(text.contains("agent bot: "), "{text}");
        assert!(f.root().join("start.sh").is_file());
        assert!(f.root().join("coor/credentials").is_file());
    }
}
