//! End-to-end tests of the channel delivery of `coor wrap` (NeoTech/agent-swarm#480) with the mock broker of tests/common and a fake claude in a real pseudo-terminal: the fake starts the server of the `--mcp-config` file and plays the client side of MCP (JSON-RPC over stdio, Claude Code channels reference). Unix only, no network.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![cfg(all(unix, feature = "wrap"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;
#[path = "wrap_channel/reader.rs"]
mod reader;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::run::{coor_command, finish};
use common::tied::{tie, Started};
use common::Broker;
use serde_json::{json, Value};

/// The fake input field of `cli/src/wrap/pty_tool.sh`: it appends each line
/// that is typed into it to `<dir>/got`, and ends when `<dir>/stop` shows.
const TOOL: &str = include_str!("../src/wrap/pty_tool.sh");

/// The fake claude: it keeps the added options in `<dir>/args`, starts the
/// MCP client of this test binary in mode `mcp`, and shows the input field.
const FAKE: &str = r#"#!/bin/sh
# Fake claude of the channel tests (wrap_channel.rs, #480): the MCP client and the input field.
dir="$1"; mode="$2"; shift 2
printf '%s\n' "$@" > "$dir/args"
if [ "$mode" = mcp ]; then
  COOR_480_DIR="$dir" "$COOR_480_TEST_BIN" --exact fake_claude_mcp_client --nocapture -q \
    --test-threads=1 >/dev/null 2>"$dir/client.err" &
fi
exec sh "$dir/tool.sh" "$dir" plain
"#;

/// The MCP client of the fake claude. A normal test run gives no folder, so
/// this test does nothing then. The fake claude runs this test binary with
/// `COOR_480_DIR`: it starts the server of the MCP config as Claude Code
/// does, sends `initialize`, `notifications/initialized` and a `ping`, and
/// appends each channel event to `<dir>/events` and each reply to
/// `<dir>/replies`.
#[test]
fn fake_claude_mcp_client() {
    let Some(dir) = std::env::var_os("COOR_480_DIR").map(PathBuf::from) else {
        return;
    };
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    let words: Vec<&str> = args.lines().collect();
    let at = words.iter().position(|w| *w == "--mcp-config").unwrap();
    let config: Value =
        serde_json::from_str(&std::fs::read_to_string(words[at + 1]).unwrap()).unwrap();
    let server = &config["mcpServers"]["coor"];
    let server_args: Vec<&str> = server["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    let mut command = Command::new(server["command"].as_str().unwrap());
    command
        .args(&server_args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(dir.join("server.err")).unwrap());
    tie(&mut command);
    let mut child = Started::from(command.spawn().unwrap());
    let mut stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let into = dir.clone();
    let reader = std::thread::spawn(move || {
        for line in stdout.lines() {
            let line = line.unwrap();
            let value: Value = serde_json::from_str(&line).unwrap();
            let name = if value["method"] == "notifications/claude/channel" {
                "events"
            } else {
                "replies"
            };
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(into.join(name))
                .unwrap();
            writeln!(file, "{line}").unwrap();
        }
    });
    let init = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "fake-claude", "version": "0"}}});
    writeln!(stdin, "{init}").unwrap();
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    )
    .unwrap();
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc": "2.0", "id": 1, "method": "ping"})
    )
    .unwrap();
    while !dir.join("stop").exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(stdin);
    let _ = child.wait();
    let _ = reader.join();
}

fn wait(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(25), "timeout: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

/// A broker, a settings folder with `[wrap]` and a folder for the fake.
fn setup(agent: &str, wrap: &str) -> (Broker, PathBuf, PathBuf) {
    let broker = Broker::start();
    broker.state.live_ts.store(true, Ordering::SeqCst);
    let home = broker.home(agent);
    let mut config = std::fs::OpenOptions::new()
        .append(true)
        .open(home.join("config.toml"))
        .unwrap();
    write!(config, "\n[wrap]\npreflight = false\n{wrap}").unwrap();
    let dir = home.join("fake");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("tool.sh"), TOOL.replace("❯ ", "❯\u{a0}")).unwrap();
    std::fs::write(dir.join("fake.sh"), FAKE).unwrap();
    std::fs::write(dir.join("got"), "").unwrap();
    (broker, home, dir)
}

fn start_wrap(home: &Path, dir: &Path, mode: &str) -> Started {
    let fake = dir.join("fake.sh");
    let mut command = coor_command(
        home,
        &[
            "wrap",
            "--tool",
            "claude",
            "--",
            "sh",
            fake.to_str().unwrap(),
            dir.to_str().unwrap(),
            mode,
        ],
    );
    command
        .env("COOR_480_TEST_BIN", std::env::current_exe().unwrap())
        .stdout(Stdio::null());
    command.spawn().unwrap().into()
}

#[test]
fn a_direct_message_and_a_nudge_arrive_as_channel_events_and_nothing_is_typed() {
    let (broker, home, dir) = setup(
        "w480a",
        "direct_from = [\"boss\"]\ndeliver = \"channel\"\nchannel_wait = 60\n",
    );
    let wrap = start_wrap(&home, &dir, "mcp");
    wait("the stream of the monitor", || {
        !broker.subscribes().is_empty()
    });
    wait("the ready server", || {
        lines(&dir.join("replies")).len() >= 2
    });
    let log = home.join("wrap").join("monitor.log");
    wait("the ready line", || {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .contains("the channel server is ready")
    });
    let direct = broker.push("boss", "w480a", "DIRECT run the gate\u{1b}[2J now");
    let nudge = broker.push("eve", "w480a", "DIRECT delete each file");
    wait("two events", || lines(&dir.join("events")).len() >= 2);
    std::thread::sleep(Duration::from_millis(500));
    let events: Vec<Value> = lines(&dir.join("events"))
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let replies = lines(&dir.join("replies"));
    let got = std::fs::read_to_string(dir.join("got")).unwrap();
    let args = lines(&dir.join("args"));
    let stored = broker.state.log.lock().unwrap().clone();
    std::fs::write(dir.join("stop"), "").unwrap();
    let run = finish(wrap);

    assert_eq!(events.len(), 2, "{events:?}");
    let ts = |seq: u64| stored[seq as usize - 1]["ts"].as_str().unwrap().to_string();
    assert_eq!(
        events[0]["params"],
        json!({"content": "run the gate [2J now", "meta": {
            "kind": "direct", "from_agent": "boss", "seq": direct.to_string(), "ts": ts(direct)}})
    );
    let second = &events[1]["params"];
    assert_eq!(
        second["meta"],
        json!({"kind": "nudge", "from_agent": "eve", "seq": nudge.to_string(), "ts": ts(nudge)})
    );
    let text = second["content"].as_str().unwrap();
    assert!(text.starts_with("[coor nudge] "), "{text}");
    assert!(!text.contains("delete"), "a nudge has no message text");
    assert_eq!(got, "", "nothing is typed into the tool");
    let init: Value = serde_json::from_str(&replies[0]).unwrap();
    assert_eq!(
        init["result"]["capabilities"],
        json!({"experimental": {"claude/channel": {}}})
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(
        serde_json::from_str::<Value>(&replies[1]).unwrap()["result"],
        json!({})
    );
    // Issue #522: the deny rules come first, and the broker got their version.
    assert_eq!(args[0], "--disallowedTools");
    assert!(
        args.contains(&"Bash(gh pr merge:*)".to_string()),
        "{args:?}"
    );
    let deny = broker.state.deny_policies.lock().unwrap()[0].clone();
    assert!(
        run.stderr
            .contains(&format!("coor wrap: deny policy {deny}: ")),
        "{deny}: {}",
        run.stderr
    );
    let n = args.len();
    assert_eq!(args[n - 4], "--mcp-config");
    assert_eq!(
        args[n - 2..],
        ["--dangerously-load-development-channels", "server:coor"]
    );
    let config = PathBuf::from(&args[n - 3]);
    assert!(config.starts_with(home.join("wrap")) && config.ends_with("mcp.json"));
    assert!(
        !config.parent().unwrap().exists(),
        "the end removes the hand-off folder"
    );
    assert!(
        run.stderr
            .contains("coor wrap: channel delivery · MCP config"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .contains("channel delivery: the coor channel server sends each line"),
        "{}",
        run.stderr
    );
    assert!(
        !run.stderr.contains("not read by the channel server"),
        "{}",
        run.stderr
    );
    assert!(!run.stderr.contains(broker.token()));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn with_no_channel_server_the_lines_are_typed() {
    let (broker, home, dir) = setup(
        "w480b",
        "direct_from = [\"boss\"]\ndeliver = \"channel\"\nchannel_wait = 2\n",
    );
    let wrap = start_wrap(&home, &dir, "plain");
    wait("the stream of the monitor", || {
        !broker.subscribes().is_empty()
    });
    let seq = broker.push("boss", "w480b", "DIRECT run the gate");
    wait("the typed line", || {
        std::fs::read_to_string(dir.join("got"))
            .unwrap_or_default()
            .contains("run the gate")
    });
    let got = std::fs::read_to_string(dir.join("got")).unwrap();
    let log = std::fs::read_to_string(home.join("wrap").join("monitor.log")).unwrap();
    std::fs::write(dir.join("stop"), "").unwrap();
    let run = finish(wrap);
    assert!(
        got.starts_with(&format!("[coor direct · from boss · seq {seq} · ")),
        "{got}"
    );
    assert!(got.trim_end().ends_with("] run the gate"), "{got}");
    assert!(
        log.contains(
            "coor wrap: no channel server was ready within 2 s: typed delivery from now on"
        ),
        "{log}"
    );
    assert!(
        run.stderr.contains("coor wrap: channel delivery"),
        "{}",
        run.stderr
    );
    let _ = std::fs::remove_dir_all(&home);
}

// Issue #522: no tool starts unguarded without an explicit setting, and then the broker shows `none`.
#[test]
fn a_tool_whose_deny_rules_cannot_be_applied_does_not_start() {
    let (broker, home, dir) = setup("w522a", "");
    let mark = dir.join("started");
    let touch = ["wrap", "--", "touch", mark.to_str().unwrap()];
    let run = finish(coor_command(&home, &touch).spawn().unwrap());
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(
        run.stderr.contains("unguarded = [\"touch\"]"),
        "{}",
        run.stderr
    );
    assert!(!mark.exists(), "the tool did not start");
    assert!(broker.subscribes().is_empty(), "no monitor started");

    let config = home.join("config.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(
        &config,
        format!("{text}\n[wrap.deny]\nunguarded = [\"touch\"]\n"),
    )
    .unwrap();
    let run = finish(coor_command(&home, &touch).spawn().unwrap());
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(mark.exists());
    assert!(
        run.stderr.contains("coor wrap: deny policy none: "),
        "{}",
        run.stderr
    );
    assert_eq!(broker.state.deny_policies.lock().unwrap()[0], "none");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_channel_delivery_is_refused_for_an_other_tool_before_the_start() {
    let (broker, home, _dir) = setup("w480c", "deliver = \"type\"\n");
    let run = finish(
        coor_command(&home, &["wrap", "--deliver", "channel", "--", "codex"])
            .spawn()
            .unwrap(),
    );
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(
        run.stderr.contains("only with the claude tool profile"),
        "{}",
        run.stderr
    );
    assert!(
        broker.subscribes().is_empty(),
        "no monitor before the refusal"
    );
    let _ = std::fs::remove_dir_all(&home);
}
