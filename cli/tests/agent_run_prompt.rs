//! `coor agent run` of NeoTech/agent-swarm#561: a pause that comes while the loop reads the prompt file of the clone starts no session, and the inbox stays for the next one; against the local test broker and fake tool programs.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::fs::File;
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{Duration, Instant};

    use coor::agent::env_file::AgentEnv;

    use super::common::agent_run::{read, Agent};
    use super::common::tied::Started;
    use super::common::wait_for;

    const ORDER: &str = "ORDER review #9\n";

    /// A loop that is blocked in the read of `SKILL.md` of its clone.
    struct Blocked {
        agent: Agent,
        child: Started,
        skill: PathBuf,
        /// The read ends when this closes.
        writer: File,
    }

    impl Blocked {
        fn new() -> Blocked {
            let agent = Agent::new("claude", &[]);
            let env = AgentEnv::read(&agent.root().join("agent.env"))
                .unwrap()
                .unwrap();
            let skill =
                PathBuf::from(env.get("CLONE").unwrap()).join(".claude/skills/coor/SKILL.md");
            std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
            let _ = std::fs::remove_file(&skill);
            let made = Command::new("mkfifo").arg(&skill).status().unwrap();
            assert!(made.success());
            std::fs::write(agent.root().join("inbox.d/new.jsonl"), ORDER).unwrap();
            let child = agent.spawn(&["--rounds", "1"], "ok");
            // The open fails (ENXIO) until the loop has the FIFO open to read.
            let end = Instant::now() + Duration::from_secs(20);
            let writer = loop {
                let open = std::fs::OpenOptions::new()
                    .write(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(&skill);
                if let Ok(file) = open {
                    break file;
                }
                assert!(Instant::now() < end, "no prompt read:\n{}", agent.log());
                std::thread::sleep(Duration::from_millis(20));
            };
            Blocked {
                agent,
                child,
                skill,
                writer,
            }
        }

        /// End the read: the loop must log `pause`, start no session and
        /// keep the inbox, with `more` new lines. Then `resume` ends the
        /// pause: one session starts and takes the inbox.
        fn pauses_then_resumes(self, pause: &str, more: usize, resume: impl Fn(&Agent)) {
            let Blocked {
                agent,
                mut child,
                skill,
                writer,
            } = self;
            // The next round reads the prompt that is built into coor.
            std::fs::remove_file(&skill).unwrap();
            drop(writer);
            agent.wait_log(pause, 10);
            std::thread::sleep(Duration::from_millis(1500));
            assert!(agent.calls().is_empty(), "{}", agent.log());
            let new = agent.root().join("inbox.d/new.jsonl");
            let inbox = read(&new);
            assert!(inbox.starts_with(ORDER), "{inbox}\n{}", agent.log());
            assert_eq!(inbox.lines().count(), 1 + more, "{inbox}\n{}", agent.log());
            resume(&agent);
            agent.wait_log("pause ended", 10);
            let start = Instant::now();
            while child.try_wait().unwrap().is_none() {
                assert!(start.elapsed() < Duration::from_secs(30), "{}", agent.log());
                std::thread::sleep(Duration::from_millis(50));
            }
            assert_eq!(agent.calls().len(), 1, "{}", agent.log());
            assert!(!new.exists(), "the next session took the inbox");
        }
    }

    #[test]
    fn a_pause_file_that_comes_during_the_prompt_read_starts_no_session_and_keeps_the_inbox() {
        let blocked = Blocked::new();
        let pause = blocked.agent.root().join("PAUSE");
        std::fs::write(&pause, "pacer\n").unwrap();
        blocked.pauses_then_resumes("pause: the PAUSE file: pacer (", 0, |_| {
            std::fs::remove_file(&pause).unwrap();
        });
    }

    fn push(agent: &Agent, to: &str, body: &str) {
        // A broker time in the future: the hold is fresh.
        agent.f.broker.push_raw(serde_json::json!({
            "v": 1, "channel": "NeoTech/Camcraft", "ts": "2099-01-01T00:00:00.000Z",
            "kind": "msg", "from": "lead", "to": to, "body": body
        }));
    }

    /// A HOLD that comes during the read, after `orders` other messages.
    fn hold_after(orders: usize) {
        let blocked = Blocked::new();
        wait_for("the subscribe", || {
            !blocked.agent.f.broker.subscribes().is_empty()
        });
        for n in 0..orders {
            push(
                &blocked.agent,
                "sender-from-token",
                &format!("ORDER review #{n}"),
            );
        }
        push(&blocked.agent, "all", "HOLD all: the week is used up");
        // The monitor gets the line, and waits for the blocked loop to take it.
        std::thread::sleep(Duration::from_secs(1));
        blocked.pauses_then_resumes("pause: HOLD all from lead", orders, |agent| {
            push(agent, "all", "GO");
        });
    }

    #[test]
    fn a_hold_that_comes_during_the_prompt_read_starts_no_session_and_keeps_the_inbox() {
        hold_after(0);
    }

    #[test]
    fn a_hold_behind_other_messages_starts_no_session_and_keeps_each_of_them() {
        // The monitor writes its cursor to the disk after each line, so the
        // HOLD comes some time after the first line.
        hold_after(30);
    }
}
