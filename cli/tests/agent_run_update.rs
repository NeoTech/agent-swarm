//! `coor agent run` and the UPDATE order (NeoTech/agent-swarm#652, order rules of #274): the loop runs `coor update-order <seq>` with no session in progress and starts the new build; against the local test broker and fake programs.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};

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

    fn pending(agent: &Agent) -> std::path::PathBuf {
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

    fn end(mut child: Running) {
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
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert_eq!(answers(&agent, seq).len(), 1);
        assert!(answers(&agent, other).is_empty());
        end(child);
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
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert!(answers(&agent, seq).is_empty(), "a session is in progress");
        term_session_pid(&tool);
        term_session_pid(&sleeper);
        wait_for("the answer", || !answers(&agent, seq).is_empty());
        end(child);
    }

    /// The new build of the test: `update-order` answers 0 (installed), and a
    /// start of the loop writes its words and ends.
    const NEW_BUILD: &str = r#"#!/bin/sh
case "$1" in
  --version) echo "coor 99.0.0 (protocol 1)" ;;
  update-order) echo "$@" >> "$FAKE_DIR/order"; exit 0 ;;
  agent) echo "$$ $@" >> "$FAKE_DIR/restarted" ;;
esac
"#;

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

    #[test]
    fn after_an_update_the_loop_starts_the_new_build_with_the_same_options() {
        let agent = Agent::new("claude", &[]);
        // The loop runs from its own file, so the test can put a new build there.
        let exe = agent.bin.join("coor-under-test");
        cp(Path::new(env!("CARGO_BIN_EXE_coor")), &exe);
        std::fs::write(agent.root().join("STOP"), "by hand\n").unwrap();
        let base = agent.command(&["--rounds", "3"], "ok");
        let mut command = Command::new(&exe);
        command.args(base.get_args());
        for (key, value) in base.get_envs() {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        let mut child = Running(
            command
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        wait_for("the subscribe", || !agent.f.broker.subscribes().is_empty());
        put(&exe, NEW_BUILD);
        let seq = push_order(&agent, "all");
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
}
