//! The first message position of an agent folder (NeoTech/agent-swarm#436): `coor agent init` and the first `coor agent run` start at the newest message, and `--from-cursor` carries the position of an old coor folder.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::path::{Path, PathBuf};

    use super::common::agent::{snapshot, Fixture};
    use super::common::agent_run::{term, Agent};
    use super::common::{run, Broker};

    const ME: &str = "sender-from-token";
    const CURSOR: &str = "cursor-neotech.camcraft";

    /// Old messages that the agent never acknowledged in the broker inbox:
    /// seq 1 to 4, and the broker names the position before the first one.
    fn old_messages(broker: &Broker) {
        broker.push("lead", ME, "ORDER old one");
        broker.push("lead", ME, "GO");
        broker.push("noise", "all", "STATUS");
        broker.push("lead", ME, "ORDER old two");
        *broker.state.inbox_after.lock().unwrap() = Some(0);
    }

    fn cursor(home: &Path) -> Option<String> {
        std::fs::read_to_string(home.join(CURSOR)).ok()
    }

    /// The old coor folder of the agent, with its position.
    fn old_folder(f: &Fixture, position: &str) -> PathBuf {
        let old = f.tmp.join("old-kit/coor");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join(CURSOR), position).unwrap();
        old
    }

    /// `coor agent init bot` as a new agent, with more words.
    fn init(f: &Fixture, more: &[&str]) -> run::Run {
        let token = format!("{}\n", f.broker.token());
        let mut words = vec![
            "bot",
            "--tool",
            "codex",
            "--token-stdin",
            "--git-base",
            &f.git_base,
        ];
        words.extend_from_slice(more);
        f.init(&words, Some(token.as_bytes()))
    }

    /// Run the loop (paused by STOP) until the log has `text`, then end it.
    fn loop_until(agent: &Agent, text: &str) {
        std::fs::write(agent.root().join("STOP"), "test\n").unwrap();
        let mut child = agent.spawn(&[], "ok");
        agent.wait_log(text, 15);
        term(&child);
        assert!(child.wait().unwrap().success());
    }

    fn inbox(agent: &Agent) -> String {
        std::fs::read_to_string(agent.root().join("inbox.d/new.jsonl")).unwrap_or_default()
    }

    #[test]
    fn init_starts_a_new_folder_at_the_newest_message() {
        let f = Fixture::new();
        old_messages(&f.broker);
        let first = f.first();
        assert_eq!(first.code, Some(0), "{}\n{}", first.stdout, first.stderr);
        assert!(
            first.stdout.contains("set the message position to 4, the newest message; unread direct messages up to it stay in coor inbox"),
            "{}",
            first.stdout
        );
        let home = f.root().join("coor");
        assert_eq!(cursor(&home).as_deref(), Some("4\n"));

        // A second run keeps the position, also with newer messages.
        f.broker.push("lead", ME, "ORDER new");
        let second = f.init(&["bot"], None);
        assert!(
            second.stdout.contains("nothing to change"),
            "{}",
            second.stdout
        );
        assert_eq!(cursor(&home).as_deref(), Some("4\n"));

        // A folder with no position is a difference, and --check writes nothing.
        std::fs::remove_file(home.join(CURSOR)).unwrap();
        let before = snapshot(&f.root());
        let check = f.init(&["bot", "--check"], None);
        assert_eq!(check.code, Some(1), "{}", check.stdout);
        assert!(
            check.stdout.contains("drift: set the message position in"),
            "{}",
            check.stdout
        );
        assert_eq!(snapshot(&f.root()), before);
    }

    #[test]
    fn the_first_session_gets_the_messages_after_init_only() {
        let agent = Agent::new("codex", &[]);
        // Make the folder again as init leaves it after the old messages.
        std::fs::remove_file(agent.root().join("coor").join(CURSOR)).unwrap();
        old_messages(&agent.f.broker);
        let again = agent.f.init(&["bot"], None);
        assert_eq!(again.code, Some(0), "{}", again.stderr);
        agent.f.broker.push("lead", ME, "ORDER after init");
        loop_until(&agent, "inbox: seq 5 from lead");
        let lines = inbox(&agent);
        assert!(
            lines.contains("ORDER after init") && !lines.contains("old"),
            "{lines}"
        );
        assert!(!agent.log().contains("GO seq"), "{}", agent.log());
    }

    #[test]
    fn run_of_a_folder_with_no_position_starts_at_the_newest_message() {
        // A folder that an older coor made: init wrote no position.
        let agent = Agent::new("codex", &[]);
        let home = agent.root().join("coor");
        std::fs::remove_file(home.join(CURSOR)).unwrap();
        old_messages(&agent.f.broker);
        loop_until(
            &agent,
            "monitor: no cursor: it starts at the newest message 4; the unread direct messages from 1 on stay in coor inbox",
        );
        assert_eq!(inbox(&agent), "", "{}", agent.log());
        assert_eq!(cursor(&home).as_deref(), Some("4\n"));
        assert!(!agent.log().contains("GO seq"), "{}", agent.log());
    }

    #[test]
    fn from_cursor_carries_the_position_of_the_old_folder() {
        let f = Fixture::new();
        old_messages(&f.broker);
        let old = old_folder(&f, "3\n");
        let old_words = old.to_str().unwrap();
        let made = init(&f, &["--from-cursor", old_words]);
        assert_eq!(made.code, Some(0), "{}\n{}", made.stdout, made.stderr);
        assert!(
            made.stdout.contains("set the message position to 3, from"),
            "{}",
            made.stdout
        );
        let home = f.root().join("coor");
        assert_eq!(cursor(&home).as_deref(), Some("3\n"));
        assert_eq!(cursor(&old).as_deref(), Some("3\n"));

        // The same command again changes nothing and says nothing.
        let same = init(&f, &["--from-cursor", old_words]);
        assert!(same.stdout.contains("nothing to change"), "{}", same.stdout);
        assert!(!same.stderr.contains("--from-cursor"), "{}", same.stderr);

        // After the agent moved on, the old position never rewinds it.
        std::fs::write(home.join(CURSOR), "4\n").unwrap();
        let later = init(&f, &["--from-cursor", old_words]);
        assert_eq!(later.code, Some(0), "{}", later.stderr);
        assert!(
            later
                .stderr
                .contains("--from-cursor is not used: the agent has the message position 4"),
            "{}",
            later.stderr
        );
        assert_eq!(cursor(&home).as_deref(), Some("4\n"));
    }

    #[test]
    fn a_bad_old_folder_is_refused_before_any_write() {
        let f = Fixture::new();
        let empty = f.tmp.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let refused = |dir: &Path, why: &str| {
            let result = init(&f, &["--from-cursor", dir.to_str().unwrap()]);
            assert_eq!(result.code, Some(2), "{why}: {}", result.stderr);
            assert!(result.stderr.contains(why), "{why}: {}", result.stderr);
            assert!(!f.root().exists(), "{why}: init wrote a folder");
        };
        refused(&empty, "no message position of this channel");
        assert_eq!(std::fs::read_dir(&empty).unwrap().count(), 0);
        refused(&f.tmp.join("missing"), "no message position");
        refused(&old_folder(&f, "abc\n"), "does not hold a sequence number");
        let old = old_folder(&f, "0\n");
        let lock = std::fs::File::create(old.join(format!("{CURSOR}.lock"))).unwrap();
        lock.lock().unwrap();
        refused(&old, "a coor monitor still uses this folder");
    }

    #[test]
    fn a_position_of_a_different_broker_is_refused() {
        let f = Fixture::new();
        old_messages(&f.broker);
        let old = old_folder(&f, "900\n");
        let result = init(&f, &["--from-cursor", old.to_str().unwrap()]);
        assert_eq!(result.code, Some(2), "{}", result.stderr);
        assert!(
            result.stderr.contains("after the newest message 4"),
            "{}",
            result.stderr
        );
        assert_eq!(cursor(&f.root().join("coor")), None);
    }
}
