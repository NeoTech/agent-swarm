//! `coor agent run` and the UPDATE order (NeoTech/agent-swarm#652, order rules of #274): the loop runs `coor update-order <seq>` with no session in progress and starts the new build; against the local test broker and fake programs.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use serde_json::json;

    use super::common::agent_run::{read, term, term_session_pid, Agent};
    use super::common::wait_for;

    /// An update order as the broker stores it, with the stamp of an admin.
    fn push_order(agent: &Agent, target: &str) -> u64 {
        agent.f.broker.push_raw(json!({
            "v": 1, "ts": "2026-12-03T10:00:00.000Z", "channel": "NeoTech/Camcraft",
            "from": "ops-admin", "to": "all", "kind": "command", "nonce": "order-nonce-1",
            "body": format!("UPDATE {target}"), "authority": "admin",
            "command": {"cmd": "update", "args": [target]},
        }))
    }

    /// The bodies of the answers that the loop posted for the order `seq`.
    fn answers(agent: &Agent, seq: u64) -> Vec<String> {
        let posts = agent.f.broker.state.posts.lock().unwrap();
        posts
            .iter()
            .filter(|post| post["reply_to"] == seq)
            .map(|post| post["body"].as_str().unwrap().to_string())
            .collect()
    }

    fn pending(agent: &Agent) -> PathBuf {
        agent.root().join("update-order.seq")
    }

    /// A failed test must not leave its loop: it holds the output of the test run.
    struct Running(Child);

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn end_loop(mut child: Running) {
        term(&child.0);
        assert!(child.0.wait().unwrap().success());
    }

    /// The broker has an older version, so the order installs nothing: the
    /// answer proves that the loop ran the command.
    #[test]
    fn the_loop_answers_an_update_order_for_all_also_during_a_pause() {
        let agent = Agent::new("claude", &[]);
        *agent.f.broker.state.health_version.lock().unwrap() = "0.0.1";
        std::fs::write(agent.root().join("STOP"), "by hand\n").unwrap();
        let child = Running(agent.spawn(&[], "ok"));
        wait_for("the subscribe", || !agent.f.broker.subscribes().is_empty());
        let other = push_order(&agent, "a-different-agent");
        let seq = push_order(&agent, "all");
        wait_for("the answer", || !answers(&agent, seq).is_empty());
        let answer = answers(&agent, seq);
        assert!(
            answer[0].starts_with("ACK UPDATE refused: no downgrade"),
            "{answer:?}"
        );
        wait_for("the end of the order", || !pending(&agent).exists());
        // The order is handled one time, and an order for a different agent is not handled.
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(answers(&agent, seq).len(), 1);
        assert!(answers(&agent, other).is_empty());
        end_loop(child);
        agent.assert_no_token(&[]);
    }

    #[test]
    fn an_order_during_a_session_waits_for_the_end_of_the_session() {
        let agent = Agent::new("claude", &[]);
        *agent.f.broker.state.health_version.lock().unwrap() = "0.0.1";
        let child = Running(agent.spawn(&[], "hang"));
        let (tool, sleeper) = agent.session_pids();
        let seq = push_order(&agent, "all");
        wait_for("the kept order", || pending(&agent).exists());
        std::thread::sleep(Duration::from_secs(1));
        assert!(answers(&agent, seq).is_empty(), "a session is in progress");
        term_session_pid(&tool);
        term_session_pid(&sleeper);
        wait_for("the answer", || !answers(&agent, seq).is_empty());
        end_loop(child);
    }

    /// A fake build with this version: `update-order` writes its words and
    /// does `order`, and a start of the loop writes its words and ends.
    fn build(version: &str, order: &str) -> String {
        format!(
            r#"#!/bin/sh
case "$1" in
  --version) echo "coor {version} (protocol 1)" ;;
  update-order) echo "$@" >> "$FAKE_DIR/order"; {order} ;;
  agent) echo "$$ $@" >> "$FAKE_DIR/restarted" ;;
esac
"#
        )
    }

    /// `cp` makes the file: when this process writes a program, a process that
    /// a parallel test starts can hold it open, and its start then fails
    /// (`ETXTBSY`).
    fn cp(from: &Path, to: &Path) {
        assert!(Command::new("cp")
            .args([from, to])
            .status()
            .unwrap()
            .success());
    }

    fn put(path: &Path, text: &str) {
        let (source, new) = (path.with_extension("txt"), path.with_extension("new"));
        std::fs::write(&source, text).unwrap();
        cp(&source, &new);
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&new, path).unwrap();
    }

    /// Start the loop from its own file, so a test can put a new build there.
    fn spawn_own(agent: &Agent, args: &[&str], mode: &str) -> (Running, PathBuf) {
        let exe = agent.bin.join("coor-under-test");
        cp(Path::new(env!("CARGO_BIN_EXE_coor")), &exe);
        let base = agent.command(args, mode);
        let mut command = Command::new(&exe);
        command.args(base.get_args());
        for (key, value) in base.get_envs() {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        command.stdout(Stdio::null()).stderr(Stdio::null());
        let child = Running(command.spawn().unwrap());
        wait_for("the subscribe", || !agent.f.broker.subscribes().is_empty());
        (child, exe)
    }

    fn stop_file(agent: &Agent) -> PathBuf {
        let path = agent.root().join("STOP");
        std::fs::write(&path, "by hand\n").unwrap();
        path
    }

    /// The preflight of a test host: no limit, and a usage that is not known is "full".
    fn preflight_config(agent: &Agent, min_disk_gb: &str) {
        let path = agent.root().join("coor/config.toml");
        let mut text = read(&path);
        text.push_str(&format!(
            "\n[preflight]\nmin_disk_gb = {min_disk_gb}\nmin_memory_mb = 0\nmax_swap_percent = 100.0\nmax_load = 1000000.0\n\
             \n[preflight.usage.claude]\nformat = \"used-lines\"\nunknown_action = \"full\"\ncommand = [\"/bin/sh\", \"-c\", \"true\"]\n"
        ));
        std::fs::write(&path, text).unwrap();
    }

    #[test]
    fn after_an_update_the_loop_starts_the_new_build_with_the_same_options() {
        let agent = Agent::new("claude", &[]);
        let (mut child, exe) = spawn_own(&agent, &["--rounds", "3"], "hang");
        // The install and the order come during a session.
        let (tool, sleeper) = agent.session_pids();
        put(&exe, &build("99.0.0", "exit 0"));
        let seq = push_order(&agent, "all");
        wait_for("the kept order", || pending(&agent).exists());
        term_session_pid(&tool);
        term_session_pid(&sleeper);
        let restarted = agent.fake.join("restarted");
        wait_for("the new build", || !read(&restarted).is_empty());
        assert!(child.0.wait().unwrap().success());
        // The same process id: a service manager sees no end of the loop.
        let words = format!("{} agent run bot --rounds 3\n", child.0.id());
        assert_eq!(read(&restarted), words);
        let order = read(&agent.fake.join("order"));
        assert!(
            order.starts_with(&format!("update-order {seq} --home ")),
            "{order}"
        );
    }

    #[test]
    fn a_loop_with_no_order_starts_the_build_that_a_different_agent_installed() {
        let agent = Agent::new("claude", &[]);
        stop_file(&agent);
        let (mut child, exe) = spawn_own(&agent, &[], "ok");
        push_order(&agent, "a-different-agent");
        put(&exe, &build("99.0.0", "exit 0"));
        let restarted = agent.fake.join("restarted");
        wait_for("the new build", || !read(&restarted).is_empty());
        assert!(child.0.wait().unwrap().success());
        assert_eq!(read(&agent.fake.join("order")), "");
    }

    /// On Linux the path of the running program then names a deleted file.
    #[test]
    fn the_rounds_go_on_after_a_different_agent_replaced_the_executable() {
        let agent = Agent::new("claude", &[("PREFLIGHT", "on")]);
        preflight_config(&agent, "0.0");
        let (child, exe) = spawn_own(&agent, &[], "ok");
        agent.wait_log("session end", 30);
        let new = exe.with_extension("new");
        cp(&exe, &new);
        std::fs::rename(&new, &exe).unwrap();
        let before = agent.sessions().len();
        // The second session after the rename had its preflight after it.
        let end = Instant::now() + Duration::from_secs(40);
        while agent.sessions().len() < before + 2 {
            assert!(Instant::now() < end, "no new session:\n{}", agent.log());
            std::thread::sleep(Duration::from_millis(50));
        }
        end_loop(child);
        assert!(!agent.log().contains("cannot run"), "{}", agent.log());
    }

    #[test]
    fn a_stop_during_the_update_starts_no_session() {
        let agent = Agent::new("claude", &[]);
        let stop = stop_file(&agent);
        let (child, exe) = spawn_own(&agent, &[], "ok");
        put(&exe, &build(coor::VERSION, "sleep 30"));
        push_order(&agent, "all");
        let order = agent.fake.join("order");
        wait_for("the command", || !read(&order).is_empty());
        std::fs::remove_file(&stop).unwrap();
        end_loop(child);
        assert!(!agent.log().contains("session start"), "{}", agent.log());
        assert!(pending(&agent).exists(), "the next start handles the order");
    }

    #[test]
    fn an_order_in_the_sleep_or_in_a_preflight_wait_does_not_wait_for_its_end() {
        for (preflight, min_disk_gb, text) in [
            ("off", "0.0", "session end"),
            ("on", "1000000000.0", "preflight WAIT"),
        ] {
            let sleeps = [("SLEEP_S", "600"), ("IDLE_SLEEP_S", "600")];
            let agent = Agent::new(
                "claude",
                &[&sleeps[..], &[("PREFLIGHT", preflight)]].concat(),
            );
            preflight_config(&agent, min_disk_gb);
            *agent.f.broker.state.health_version.lock().unwrap() = "0.0.1";
            let child = Running(agent.spawn(&[], "ok"));
            agent.wait_log(text, 30);
            let seq = push_order(&agent, "all");
            wait_for("the answer", || !answers(&agent, seq).is_empty());
            end_loop(child);
        }
    }

    #[test]
    fn an_error_that_a_new_try_cannot_repair_ends_the_order() {
        let agent = Agent::new("claude", &[]);
        stop_file(&agent);
        // No message of the channel log has this seq.
        std::fs::write(pending(&agent), "999\n").unwrap();
        let child = Running(agent.spawn(&[], "ok"));
        agent.wait_log("update order (seq 999): exit Some(2); a new try cannot", 20);
        wait_for("the end of the order", || !pending(&agent).exists());
        end_loop(child);
        assert!(!agent.log().contains("next try"), "{}", agent.log());
    }

    #[test]
    fn an_order_that_a_different_run_blocks_gets_a_new_try() {
        let agent = Agent::new("claude", &[]);
        stop_file(&agent);
        let name = "coor/update-order-neotech.camcraft-sender-from-token.lock";
        let lock = std::fs::File::create(agent.root().join(name)).unwrap();
        lock.lock().unwrap();
        let child = Running(agent.spawn(&[], "ok"));
        wait_for("the subscribe", || !agent.f.broker.subscribes().is_empty());
        let seq = push_order(&agent, "all");
        agent.wait_log("update order: exit Some(6); next try in 60 s", 20);
        end_loop(child);
        assert!(pending(&agent).exists());
        assert!(answers(&agent, seq).is_empty());
    }

    #[test]
    fn an_order_file_that_stays_does_not_run_the_command_in_each_pass() {
        let agent = Agent::new("claude", &[]);
        stop_file(&agent);
        let (child, exe) = spawn_own(&agent, &[], "ok");
        // The command makes the agent folder read-only: the loop cannot remove the file.
        let order = r#"chmod 555 "$(dirname "$4")"; exit 3"#;
        put(&exe, &build(coor::VERSION, order));
        push_order(&agent, "all");
        agent.wait_log("cannot remove", 20);
        std::thread::sleep(Duration::from_secs(3));
        let runs = read(&agent.fake.join("order")).lines().count();
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(agent.root(), mode).unwrap();
        end_loop(child);
        assert_eq!(runs, 1);
    }
}
