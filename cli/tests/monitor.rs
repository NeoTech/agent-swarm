//! The `coor monitor` binary against the local mock broker: `--once`, the cursor file and a restart; behaviour from NeoTech/agent-swarm#3 and docs/protocol.md (section 5).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::run::{coor, coor_command, finish};
use common::tied::Started;
use common::{wait_for, write_credentials, Broker};

const CURSOR: &str = "cursor-neotech.camcraft";

#[test]
fn once_prints_the_first_new_message_then_exits_and_writes_the_cursor() {
    let broker = Broker::start();
    broker.push("old-agent", "all", "old news 1");
    broker.push("old-agent", "all", "old news 2");
    let home = broker.home("m5-worker-2");
    let child = Started::from(coor_command(&home, &["monitor", "--once"]).spawn().unwrap());
    // A first run starts at the newest message: it subscribes after 2.
    wait_for("subscribe", || broker.subscribes() == vec![2]);
    broker.push("m5-coordinator", "all", "main is green");
    broker.push("m5-coordinator", "all", "a later message");
    let run = finish(child);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.seqs(), vec![3], "one line, the first new message");
    assert!(run.stdout.contains("main is green"));
    assert_eq!(std::fs::read_to_string(home.join(CURSOR)).unwrap(), "3\n");
    // The token is not in the output and not in a URL.
    assert!(!run.stdout.contains(broker.token()) && !run.stderr.contains(broker.token()));
    for line in broker.state.request_lines.lock().unwrap().iter() {
        assert!(!line.contains(broker.token()), "{line}");
    }
}

#[test]
fn a_restart_continues_after_the_stored_sequence() {
    let broker = Broker::start();
    for n in 1..=4 {
        broker.push("m5-coordinator", "all", &format!("message {n}"));
    }
    let home = broker.home("m5-worker-2");
    std::fs::write(home.join(CURSOR), "2\n").unwrap();
    let first = coor(&home, &["monitor", "--once"]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    assert_eq!(
        first.seqs(),
        vec![3],
        "1 and 2 were read before the restart"
    );
    let second = coor(&home, &["monitor", "--once"]);
    assert_eq!(second.seqs(), vec![4], "no loss and no repeat");
    assert_eq!(broker.subscribes(), vec![2, 3]);
    assert_eq!(std::fs::read_to_string(home.join(CURSOR)).unwrap(), "4\n");
    // --from sets the position: 0 gives the whole log again.
    let replay = coor(&home, &["monitor", "--once", "--from", "0"]);
    assert_eq!(replay.seqs(), vec![1]);
}

#[test]
fn a_refused_token_ends_the_monitor_with_one_line() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    write_credentials(&home, "token = \"wrong-token-value\"\n", 0o600);
    let run = coor(&home, &["monitor"]);
    assert_eq!(run.code, Some(1));
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .starts_with("coor monitor: the broker refused the request: HTTP 401 unauthorized"),
        "{}",
        run.stderr
    );
    assert_eq!(run.stderr.lines().count(), 1);
    assert!(!run.stderr.contains("wrong-token-value"));
}

#[test]
fn a_damaged_cursor_file_is_refused() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    std::fs::write(home.join(CURSOR), "garbage").unwrap();
    let run = coor(&home, &["monitor", "--once"]);
    assert_eq!(run.code, Some(2));
    assert!(
        run.stderr.contains("does not hold a sequence number"),
        "{}",
        run.stderr
    );
    assert!(broker.state.request_lines.lock().unwrap().is_empty());
}

#[test]
fn help_and_bad_options() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    let help = coor(&home, &["monitor", "--help"]);
    assert_eq!(help.code, Some(0));
    assert!(help.stdout.contains("--once") && help.stdout.contains("COOR_HOME"));
    assert_eq!(coor(&home, &["monitor", "--bogus"]).code, Some(2));
    assert_eq!(coor(&home, &["monitor", "extra"]).code, Some(2));
}

/// The lock is from the operating system, so it ends with the process. A
/// killed monitor (a crash) does not block the next one.
#[test]
fn a_second_monitor_exits_2_and_a_killed_monitor_leaves_no_lock() {
    let broker = Broker::start();
    broker.push("old-agent", "all", "old news");
    let home = broker.home("m5-worker-2");
    let mut first = Started::from(coor_command(&home, &["monitor"]).spawn().unwrap());
    wait_for("subscribe", || broker.subscribes() == vec![1]);
    let second = coor(&home, &["monitor", "--once"]);
    assert_eq!(second.code, Some(2));
    assert_eq!(second.stdout, "");
    assert!(
        second
            .stderr
            .starts_with("coor monitor: a different coor monitor uses the cursor"),
        "{}",
        second.stderr
    );
    assert_eq!(second.stderr.lines().count(), 1);
    assert_eq!(
        broker.subscribes(),
        vec![1],
        "the second monitor made no request"
    );
    first.kill().unwrap();
    first.wait().unwrap();
    broker.push("m5-coordinator", "all", "after the crash");
    let third = coor(&home, &["monitor", "--once"]);
    assert_eq!(third.code, Some(0), "{}", third.stderr);
    assert_eq!(third.seqs(), vec![2]);
}

#[cfg(unix)]
#[test]
fn a_settings_folder_that_other_users_can_open_gives_one_diagnostic() {
    use std::os::unix::fs::PermissionsExt;
    let broker = Broker::start();
    broker.push("a1", "all", "one");
    let home = broker.home("m5-worker-2");
    std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = coor(&home, &["monitor", "--once", "--from", "0"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.seqs(), vec![1], "the monitor continues");
    assert!(
        run.stderr.starts_with("coor monitor: the folder "),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains("0755") && run.stderr.contains("chmod 700"),
        "{}",
        run.stderr
    );
    assert_eq!(run.stderr.lines().count(), 1);
}

#[test]
fn first_monitor_replays_an_unread_direct_message_before_the_head() {
    let broker = Broker::start();
    broker.push("sender", "all", "old broadcast");
    broker.push("operator", "offline-worker", "pending direct message");
    broker.push("sender", "all", "newer broadcast");
    *broker.state.inbox_after.lock().unwrap() = Some(1);
    let home = broker.home("offline-worker");
    let result = coor(&home, &["monitor", "--once"]);
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(result.seqs(), [2]);
    assert!(result.stdout.contains("pending direct message"));
    assert!(broker
        .state
        .request_lines
        .lock()
        .unwrap()
        .iter()
        .any(|request| {
            request.starts_with("GET /v1/channels/NeoTech/Camcraft/messages?after=1&")
        }));
    assert_eq!(std::fs::read_to_string(home.join(CURSOR)).unwrap(), "2\n");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn acknowledgement_prints_one_human_readable_line_and_advances_the_cursor() {
    let broker = Broker::start();
    let home = broker.home("worker-one");
    broker.push("sender-one", "all", "Please inspect the build.");
    broker.push_raw(serde_json::json!({
        "v": 1, "ts": "2026-12-01T10:00:00Z", "channel": "NeoTech/Camcraft",
        "from": "web-console:operator", "to": "worker-one", "kind": "ack", "body": "", "reply_to": 1
    }));
    let run = coor(&home, &["monitor", "--once", "--from", "1"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout, "ack 1 by web-console:operator\n");
    assert_eq!(std::fs::read_to_string(home.join(CURSOR)).unwrap(), "2\n");
    assert!(!run.stdout.contains(broker.token()));
}

#[test]
fn a_too_large_refusal_names_the_cursor_file_and_the_recovery() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    broker
        .state
        .raw_frames
        .lock()
        .unwrap()
        .push(r#"{"error":{"code":"too_large","message":"the replay is too large"}}"#.into());
    let run = coor(&home, &["monitor", "--once"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(run.stderr.contains("HTTP 413 too_large"), "{}", run.stderr);
    let path = home.join(CURSOR);
    assert!(
        run.stderr
            .contains(&format!("the cursor file {} can be stale", path.display())),
        "{}",
        run.stderr
    );
    for words in [
        "start coor monitor again",
        "the messages after the old cursor are skipped",
        "read them first with coor inbox, or read the state on GitHub",
    ] {
        assert!(run.stderr.contains(words), "{words}: {}", run.stderr);
    }
    // A monitor with --from writes the cursor and gets 413 again (#243).
    assert!(!run.stderr.contains("--from"), "{}", run.stderr);
    assert!(!run.stderr.contains("stop this monitor"), "{}", run.stderr);
}
