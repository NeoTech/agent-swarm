//! `coor agent new` on two channels (NeoTech/agent-swarm#500): the local agent id check compares the channel, without regard to case, against the local test broker.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;

    use super::common::agent::Fixture;
    use super::common::agent_new::{agent, token_file, wrap_first};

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
}
