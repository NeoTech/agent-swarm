//! `coor job run` of NeoTech/agent-swarm#399 against the local test broker: a one-task job with its own identity, its lease released and its folder removed at the end.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use super::common::{run, Broker};

    fn job(starter: &std::path::Path, token_file: &std::path::Path, script: &str) -> run::Run {
        let token_file = token_file.display().to_string();
        let mut command = run::coor_command(
            starter,
            &[
                "job",
                "run",
                "--token-file",
                &token_file,
                "--",
                "/bin/sh",
                "-c",
                script,
            ],
        );
        command.env("COOR_BIN", env!("CARGO_BIN_EXE_coor"));
        run::finish(command.spawn().unwrap())
    }

    #[test]
    fn a_job_takes_a_lease_as_its_own_id_and_coor_cleans_up_after_it() {
        let broker = Broker::start();
        let starter = broker.home("me");
        let job_home = broker.agent_home("job-1");
        let script = r#"echo "home=$COOR_HOME"; grep agent_id "$COOR_HOME/config.toml"
"$COOR_BIN" lease take 7 || exit 9
exit 3"#;
        let ran = job(&starter, &job_home.join("credentials"), script);
        assert_eq!(ran.code, Some(3), "{}\n{}", ran.stdout, ran.stderr);
        let folder = starter.join("jobs/job-1");
        assert!(
            ran.stdout.contains(&format!("home={}\n", folder.display())),
            "{}",
            ran.stdout
        );
        assert!(
            ran.stdout.contains("agent_id = \"job-1\""),
            "{}",
            ran.stdout
        );
        assert!(
            ran.stderr.contains("released the lease issue:7 of job-1"),
            "{}",
            ran.stderr
        );
        assert!(!folder.exists(), "the job folder stays");
        // The lease is free again: the starter can take it.
        let take = run::coor(&starter, &["lease", "take", "7"]);
        assert_eq!(take.code, Some(0), "{}", take.stderr);
        for text in [&ran.stdout, &ran.stderr] {
            assert!(!text.contains(broker.token()), "the token is in the output");
        }
        let _ = std::fs::remove_dir_all(&starter);
        let _ = std::fs::remove_dir_all(&job_home);
    }

    #[test]
    fn a_refused_token_or_a_headless_session_starts_no_job() {
        let broker = Broker::start();
        let starter = broker.home("me");
        let bad = starter.join("bad.cred");
        run::write_secret_fixture(&bad, "token = \"not-a-known-token\"\n", 0o600);
        let ran = job(&starter, &bad, "exit 0");
        assert_eq!(ran.code, Some(2), "{}", ran.stderr);
        assert!(
            ran.stderr.contains("refused the job token"),
            "{}",
            ran.stderr
        );
        assert!(!starter.join("jobs").exists());

        let job_home = broker.agent_home("job-2");
        let token_file = job_home.join("credentials").display().to_string();
        let mut command = run::coor_command(
            &starter,
            &[
                "job",
                "run",
                "--token-file",
                &token_file,
                "--",
                "/bin/sh",
                "-c",
                "exit 0",
            ],
        );
        command.env("COOR_SESSION_HOME", &starter);
        let ran = run::finish(command.spawn().unwrap());
        assert_eq!(ran.code, Some(2), "{}", ran.stderr);
        assert!(ran.stderr.contains("'coor job'"), "{}", ran.stderr);
        assert!(!starter.join("jobs").exists());
        let _ = std::fs::remove_dir_all(&starter);
        let _ = std::fs::remove_dir_all(&job_home);
    }
}
