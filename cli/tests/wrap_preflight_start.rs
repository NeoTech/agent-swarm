//! End-to-end tests of `coor wrap` with `nudge = false` and of a start that preflight holds (NeoTech/agent-swarm#541), with the mock broker of tests/common and a fake tool in a pseudo-terminal. Unix only, no network.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![cfg(all(unix, feature = "wrap"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::run::{coor, finish, free_addr};
use common::tied::Started;
use common::wrap_fake::{setup, spawn_channel_wrap, spawn_wrap, wait};
use common::Broker;
use serde_json::json;

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// Replace one text of config.toml.
fn change_config(home: &Path, from: &str, to: &str) {
    let path = home.join("config.toml");
    let text = read(&path);
    assert!(text.contains(from), "{text}");
    std::fs::write(&path, text.replace(from, to)).unwrap();
}

/// The channel client of the fake claude: this test binary is that program.
#[test]
fn fake_claude_channel_client() {
    common::wrap_fake::channel_client();
}

/// `nudge = false`: the usage is over the limit after the start, and each
/// direct message goes to the tool at once, in the order of `seq`, as on the
/// main branch before #541. `into` is the file with the lines that the tool got.
fn nudge_off(broker: &Broker, home: PathBuf, dir: &Path, agent: &str, wrap: Started, into: &str) {
    let into = dir.join(into);
    let checks = || read(&dir.join("usage_count"));
    let at_start = checks();
    std::fs::write(dir.join("pct"), "96").unwrap();
    broker.push("boss", agent, "DIRECT GO one");
    let now = jiff::Timestamp::now().to_string();
    for name in [agent, "other-agent"] {
        broker.push_raw(json!({"v": 1, "ts": now, "channel": common::CHANNEL, "from": "admin",
            "to": "all", "kind": "command", "body": "pause", "command": {"cmd": "pause", "args": [name]}}));
    }
    broker.push("boss", agent, "DIRECT HOLD two");
    broker.push("eve", agent, "a message with no direct word");
    broker.push("boss", agent, "DIRECT task three");
    wait("the last message", || read(&into).contains("task three"));
    std::fs::write(dir.join("stop"), "").unwrap();
    let _ = finish(wrap);
    let got = read(&into);
    let at = ["GO one", "HOLD two", "task three"].map(|text| got.find(text).unwrap());
    assert!(at.is_sorted(), "{got}");
    assert_eq!(got.lines().count(), 3, "no nudge and no level line: {got}");
    assert_eq!(checks(), at_start, "no check after the start");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn with_the_nudges_off_the_typed_delivery_has_no_gate() {
    let (broker, home, dir) = setup("w541f", "10");
    change_config(&home, "[wrap]\n", "[wrap]\nnudge = false\n");
    let wrap = spawn_wrap(&home, &dir);
    wait("session started", || dir.join("started").exists());
    wait("monitor connected", || !broker.subscribes().is_empty());
    nudge_off(&broker, home, &dir, "w541f", wrap, "got");
}

#[test]
fn with_the_nudges_off_the_channel_delivery_has_no_gate() {
    let (broker, home, dir) = setup("w541g", "10");
    change_config(&home, "[wrap]\n", "[wrap]\nnudge = false\n");
    let wrap = spawn_channel_wrap(&home, &dir);
    let log = home.join("wrap").join("monitor.log");
    wait("channel server ready", || {
        read(&log).contains("the channel server is ready")
    });
    nudge_off(&broker, home, &dir, "w541g", wrap, "events");
}

/// A broker with no preflight route does not hold the start.
#[test]
fn a_broker_with_no_preflight_route_does_not_hold_the_start() {
    let (_broker, home, dir) = setup("w541h", "10");
    let check = coor(&home, &["preflight", "--tool", "claude"]);
    assert!(
        check.stderr.contains("does not store preflight results"),
        "{}",
        check.stderr
    );
    let wrap = spawn_wrap(&home, &dir);
    wait("session started", || dir.join("started").exists());
    std::fs::write(dir.join("stop"), "").unwrap();
    let run = finish(wrap);
    assert!(!run.stderr.contains("WAIT"), "{}", run.stderr);
    // Issue #579: the user sees that the checks of the broker are off.
    let warning = "coor wrap: preflight: the broker does not store preflight results";
    assert_eq!(run.stderr.matches(warning).count(), 1, "{}", run.stderr);
    assert!(read(&home.join("wrap").join("monitor.log")).contains(warning));
    let _ = std::fs::remove_dir_all(&home);
}

/// Issue #579: a held start shows the warning too. Usage over the limit
/// gives `WAIT`, and the broker has no preflight route.
#[test]
fn a_held_start_shows_the_broker_with_no_preflight_route() {
    let (_broker, home, dir) = setup("w579c", "96");
    let mut wrap = spawn_wrap(&home, &dir);
    let log = home.join("wrap").join("monitor.log");
    wait("the ways out", || read(&log).contains("Ctrl-C ends"));
    let _ = wrap.kill();
    let run = finish(wrap);
    assert!(run.stderr.contains("WAIT"), "{}", run.stderr);
    let warning = "coor wrap: preflight: the broker does not store preflight results";
    assert!(run.stderr.contains(warning), "{}", run.stderr);
    assert!(read(&log).contains(warning), "{}", read(&log));
    assert!(!dir.join("started").exists(), "the tool started");
    let _ = std::fs::remove_dir_all(&home);
}

/// Issue #579: the check of a task asks the broker and the channel of the
/// session, also after a change of config.toml. No broker is at the new address.
#[test]
fn a_changed_broker_in_the_config_does_not_change_the_checks() {
    let (broker, home, dir) = setup("w579b", "10");
    let wrap = spawn_wrap(&home, &dir);
    wait("session started", || dir.join("started").exists());
    wait("monitor connected", || !broker.subscribes().is_empty());
    change_config(&home, common::CHANNEL, "Other/Channel");
    change_config(&home, &broker.url(), &format!("http://{}", free_addr()));
    broker.push("boss", "w579b", "DIRECT after the change");
    let log = home.join("wrap").join("monitor.log");
    wait("the task or a WAIT", || {
        read(&dir.join("got")).contains("after the change") || read(&log).contains("WAIT")
    });
    std::fs::write(dir.join("stop"), "").unwrap();
    let _ = finish(wrap);
    assert!(!read(&log).contains("WAIT"), "{}", read(&log));
    let _ = std::fs::remove_dir_all(&home);
}

/// A broker that coor cannot reach holds the start. The terminal shows that
/// preflight runs, the reason, the next try and the ways out.
#[test]
fn a_broker_that_does_not_answer_holds_the_start_with_a_message() {
    let (broker, home, dir) = setup("w541i", "10");
    change_config(&home, &broker.url(), &format!("http://{}", free_addr()));
    let mut wrap = spawn_wrap(&home, &dir);
    let log = home.join("wrap").join("monitor.log");
    wait("the ways out", || read(&log).contains("Ctrl-C ends"));
    // The time for a tool that must not start.
    std::thread::sleep(Duration::from_millis(300));
    let _ = wrap.kill();
    let run = finish(wrap);
    let at = [
        "coor wrap: preflight runs before the start of claude",
        "coor wrap: preflight WAIT broker unreachable: next try in 60 s",
        "coor wrap: the start is held until preflight gives READY",
    ]
    .map(|line| {
        run.stderr
            .find(line)
            .unwrap_or_else(|| panic!("{line}: {}", run.stderr))
    });
    assert!(at.is_sorted(), "{}", run.stderr);
    assert!(run.stderr.contains("'preflight = false' in [wrap]"));
    assert!(!dir.join("started").exists(), "the tool started");
    let _ = std::fs::remove_dir_all(&home);
}
