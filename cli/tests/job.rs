//! `coor job run` of NeoTech/agent-swarm#399 against the local test broker: a one-task job with its own identity, its lease released and its folder removed at the end.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use super::common::{run, Broker};

    fn job(starter: &std::path::Path, token_file: &std::path::Path, script: &str) -> run::Run {
        run::finish(job_command(starter, token_file, script).spawn().unwrap())
    }

    fn alive(pid: &str) -> bool {
        std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    }

    fn kill(pid: u32, signal: &str) {
        let status = std::process::Command::new("kill")
            .args(["-s", signal, &pid.to_string()])
            .status()
            .unwrap();
        assert!(status.success());
    }

    /// A job that takes lease 8, writes its pid, and sleeps; then `signal`
    /// to coor. Answers the run of coor, the pid of the job and the folder.
    fn stopped_job(signal: &str) -> (run::Run, String, std::path::PathBuf, Broker) {
        let broker = Broker::start();
        let starter = broker.home("me");
        let job_home = broker.agent_home("job-1");
        let pid_file = starter.join("job.pid");
        let script = format!(
            "\"$COOR_BIN\" lease take 8 || exit 9; echo $$ > {0}.tmp; mv {0}.tmp {0}; sleep 30",
            pid_file.display()
        );
        let child = job_command(&starter, &job_home.join("credentials"), &script)
            .spawn()
            .unwrap();
        run::wait_for("the job pid", || pid_file.exists());
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        kill(child.id(), signal);
        let ran = run::finish(child);
        let _ = std::fs::remove_dir_all(&job_home);
        (ran, pid, starter, broker)
    }

    /// #399 review: SIGTERM to coor ends the job, releases its lease and
    /// removes the folder with the token.
    #[test]
    fn sigterm_to_coor_ends_the_job_and_cleans_up() {
        let (ran, pid, starter, _broker) = stopped_job("TERM");
        assert_eq!(ran.code, Some(1), "{}", ran.stderr);
        assert!(!alive(&pid), "the job runs on after coor");
        assert!(
            ran.stderr.contains("released the lease issue:8 of job-1"),
            "{}",
            ran.stderr
        );
        assert!(!starter.join("jobs/job-1").exists());
        let _ = std::fs::remove_dir_all(&starter);
    }

    /// SIGKILL to coor: the watchdog ends the job, so no job runs on with a
    /// folder that the next run removes.
    #[test]
    fn sigkill_to_coor_ends_the_job_too() {
        let (ran, pid, starter, _broker) = stopped_job("KILL");
        assert_eq!(ran.code, None);
        run::wait_for("the end of the job", || !alive(&pid));
        let _ = std::fs::remove_dir_all(&starter);
    }

    fn job_command(
        starter: &std::path::Path,
        token_file: &std::path::Path,
        script: &str,
    ) -> std::process::Command {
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
        command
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
