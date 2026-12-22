//! End-to-end tests of preflight pace checks in `coor wrap` (NeoTech/agent-swarm#541) with the mock broker of tests/common and a fake tool in a pseudo-terminal. Unix only, no network.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![cfg(all(unix, feature = "wrap"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::run::{coor_command, finish};
use common::Broker;
use serde_json::{json, Value};

const TOOL: &str = include_str!("../src/wrap/pty_tool.sh");

const USAGE_SCRIPT: &str = r#"#!/bin/sh
dir="$1"
count_file="$dir/usage_count"
n=$(cat "$count_file" 2>/dev/null || echo 0)
n=$((n + 1))
echo "$n" > "$count_file"
pct=$(cat "$dir/pct" 2>/dev/null || echo 10)
case "$pct" in
  seq:*)
    item=$(echo "${pct#seq:}" | cut -d, -f"$n")
    [ -n "$item" ] || item=$(echo "${pct#seq:}" | awk -F, '{print $NF}')
    pct="$item"
    ;;
esac
echo "Current session: ${pct}% used"
"#;

const START_WAIT_TOOL: &str = r#"#!/bin/sh
dir="$1"
touch "$dir/started"
exec sh "$dir/tool.sh" "$dir" plain
"#;

fn wait(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(25), "timeout: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn setup(agent: &str, initial_pct: &str) -> (Broker, PathBuf, PathBuf) {
    let broker = Broker::start();
    broker.state.live_ts.store(true, Ordering::SeqCst);
    let home = broker.home(agent);
    let dir = home.join("fake");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("tool.sh"), TOOL.replace("❯ ", "❯\u{a0}")).unwrap();
    std::fs::write(dir.join("start_tool.sh"), START_WAIT_TOOL).unwrap();
    std::fs::write(dir.join("usage.sh"), USAGE_SCRIPT).unwrap();
    std::fs::write(dir.join("got"), "").unwrap();
    std::fs::write(dir.join("pct"), initial_pct).unwrap();

    let mut config = std::fs::OpenOptions::new()
        .append(true)
        .open(home.join("config.toml"))
        .unwrap();
    writeln!(
        config,
        "\n[wrap]\ndirect_from = [\"boss\"]\n\
         [preflight]\nmin_disk_gb = 0\nmax_load = 1e9\nmin_memory_mb = 0\nmax_swap_percent = 100\n\
         [preflight.usage.claude]\ncommand = [\"sh\", \"{}\", \"{}\"]\nretry = 1\nlimits = [\"Current session\"]",
        dir.join("usage.sh").display(),
        dir.display()
    )
    .unwrap();
    (broker, home, dir)
}

fn spawn_wrap(home: &Path, dir: &Path) -> Child {
    let script = dir.join("start_tool.sh");
    let mut command = coor_command(
        home,
        &[
            "wrap",
            "--tool",
            "claude",
            "--",
            "sh",
            script.to_str().unwrap(),
            dir.to_str().unwrap(),
        ],
    );
    command.stdout(Stdio::null());
    command.spawn().unwrap()
}

#[test]
fn wait_before_start_holds_session_and_monitor_until_ready_review_only() {
    let (broker, home, dir) = setup("w541a", "seq:96,88");
    let wrap = spawn_wrap(&home, &dir);
    let log = home.join("wrap").join("monitor.log");

    wait("WAIT logged before start", || {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .contains("coor wrap: preflight WAIT")
    });
    // First call was 96% -> WAIT, so before retry finishes nothing has started.
    if !dir.join("started").exists() {
        assert!(broker.subscribes().is_empty());
    }
    wait("session started on second preflight", || {
        dir.join("started").exists()
    });
    wait("review-only notice typed", || {
        std::fs::read_to_string(dir.join("got"))
            .unwrap_or_default()
            .contains("Preflight level: review-only. With review-only, take no new issue.")
    });

    std::fs::write(dir.join("stop"), "").unwrap();
    let run = finish(wrap);
    let log_text = std::fs::read_to_string(&log).unwrap();
    assert!(
        log_text.contains("coor wrap: preflight WAIT usage: claude via sh: Current session 96% used: next try in 1 s"),
        "{log_text}"
    );
    assert!(
        log_text.contains("coor wrap: preflight READY review-only: session starts review-only"),
        "{log_text}"
    );
    assert!(
        run.stderr.contains("coor wrap: preflight WAIT"),
        "{}",
        run.stderr
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn task_gate_holds_on_wait_then_delivers_review_only_notice_and_task() {
    let (broker, home, dir) = setup("w541b", "10");
    let wrap = spawn_wrap(&home, &dir);
    wait("session started", || dir.join("started").exists());
    wait("monitor connected", || !broker.subscribes().is_empty());

    // Switch usage to 96% (WAIT retry=1), then push a direct task.
    std::fs::write(dir.join("pct"), "96").unwrap();
    broker.push("boss", "w541b", "DIRECT first task");
    let log = home.join("wrap").join("monitor.log");
    wait("task preflight WAIT logged", || {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .contains("Current session 96% used: next try in 1 s")
    });
    assert_eq!(
        std::fs::read_to_string(dir.join("got")).unwrap(),
        "",
        "WAIT must hold the task"
    );

    // Lower usage to 88% (READY review-only) and verify notice arrives before the task.
    std::fs::write(dir.join("pct"), "88").unwrap();
    wait("task delivered after WAIT", || {
        std::fs::read_to_string(dir.join("got"))
            .unwrap_or_default()
            .contains("first task")
    });

    std::fs::write(dir.join("stop"), "").unwrap();
    let _ = finish(wrap);

    let got = std::fs::read_to_string(dir.join("got")).unwrap();
    let notice_pos = got
        .find("Preflight level: review-only. With review-only, take no new issue.")
        .unwrap_or_else(|| panic!("missing review-only notice: {got}"));
    let task_pos = got.find("first task").unwrap();
    assert!(notice_pos < task_pos, "notice must precede task:\n{got}");
    let _ = std::fs::remove_dir_all(&home);
}

/// Triage of PR 557: during a `WAIT`, a stop order goes to the tool at once and
/// the task still waits.
#[test]
fn a_typed_stop_order_does_not_wait_for_the_gate() {
    let (broker, home, dir) = setup("w541e", "10");
    let wrap = spawn_wrap(&home, &dir);
    wait("session started", || dir.join("started").exists());
    wait("monitor connected", || !broker.subscribes().is_empty());
    std::fs::write(dir.join("pct"), "96").unwrap();
    broker.push("boss", "w541e", "DIRECT held task");
    let read = |path: &Path| std::fs::read_to_string(path).unwrap_or_default();
    let log = home.join("wrap").join("monitor.log");
    wait("WAIT logged", || read(&log).contains("96% used: next try"));
    let got = dir.join("got");
    broker.push("boss", "w541e", "DIRECT HOLD: stop");
    wait("HOLD typed", || read(&got).contains("HOLD: stop"));
    assert!(!read(&log).contains("typed: [coor nudge]"));
    let now = jiff::Timestamp::now().to_string();
    broker.push_raw(json!({"v": 1, "ts": now, "channel": "NeoTech/Camcraft", "from": "admin",
        "to": "w541e", "kind": "command", "body": "pause", "command": {"cmd": "pause", "args": ["all"]}}));
    wait("the nudge of pause", || {
        read(&log).contains("typed: [coor nudge]")
    });
    // The gate opens: the older task must not come after the HOLD.
    std::fs::write(dir.join("pct"), "10").unwrap();
    std::thread::sleep(Duration::from_secs(5));
    std::fs::write(dir.join("stop"), "").unwrap();
    let _ = finish(wrap);
    assert!(!read(&got).contains("held task"), "{}", read(&got));
    let _ = std::fs::remove_dir_all(&home);
}

/// A tool with no profile gets no typed line, so review-only holds its start.
#[test]
fn review_only_holds_the_start_of_a_tool_with_no_profile() {
    let (broker, home, dir) = setup("w541d", "88");
    let config = home.join("config.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    // coor has no deny rules for agy: without this key it refuses the tool.
    let text =
        text.replace("usage.claude]", "usage.agy]") + "\n[wrap.deny]\nunguarded = [\"agy\"]\n";
    std::fs::write(&config, text).unwrap();
    // The form of agy: the percent is the remaining part, so 88 % is used.
    let usage = "printf 'Gemini Models\\tCurrent session\\t12%%\\t2030-01-01T00:00:00Z\\n'\n";
    std::fs::write(dir.join("usage.sh"), usage).unwrap();
    let script = dir.join("start_tool.sh");
    let words = ["wrap", "--tool", "agy", "--", "sh"];
    let paths = [script.to_str().unwrap(), dir.to_str().unwrap()];
    let mut wrap = coor_command(&home, &[&words[..], &paths[..]].concat())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let log = home.join("wrap").join("monitor.log");
    let read = || std::fs::read_to_string(&log).unwrap_or_default();
    wait("the start is held", || read().contains("preflight "));
    std::thread::sleep(Duration::from_millis(300));
    let _ = wrap.kill();
    let _ = wrap.wait();
    let text = read();
    assert!(
        text.contains("READY review-only: the tool has no profile"),
        "{text}"
    );
    assert!(!dir.join("started").exists(), "the tool started");
    assert!(broker.subscribes().is_empty());
    let _ = std::fs::remove_dir_all(&home);
}

const FAKE_CHANNEL_CLAUDE: &str = r#"#!/bin/sh
dir="$1"; shift
printf '%s\n' "$@" > "$dir/args"
COOR_541_DIR="$dir" "$COOR_541_TEST_BIN" --exact fake_claude_channel_client --nocapture -q \
  --test-threads=1 >/dev/null 2>"$dir/client.err" &
exec sh "$dir/tool.sh" "$dir" plain
"#;

#[test]
fn fake_claude_channel_client() {
    let Some(dir) = std::env::var_os("COOR_541_DIR").map(PathBuf::from) else {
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
    let mut child = Command::new(server["command"].as_str().unwrap())
        .args(&server_args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(dir.join("server.err")).unwrap())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let into = dir.clone();
    let reader = std::thread::spawn(move || {
        for line in stdout.lines() {
            let line = line.unwrap();
            let value: Value = serde_json::from_str(&line).unwrap();
            if value["method"] == "notifications/claude/channel" {
                let mut file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(into.join("events"))
                    .unwrap();
                writeln!(file, "{line}").unwrap();
            }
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
    while !dir.join("stop").exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(stdin);
    let _ = child.wait();
    let _ = reader.join();
}

#[test]
fn channel_mode_delivers_review_only_notice_and_gates_tasks_on_wait() {
    let (broker, home, dir) = setup("w541c", "88");
    std::fs::write(dir.join("channel_tool.sh"), FAKE_CHANNEL_CLAUDE).unwrap();
    let script = dir.join("channel_tool.sh");
    let wrap = coor_command(
        &home,
        &[
            "wrap",
            "--tool",
            "claude",
            "--deliver",
            "channel",
            "--",
            "sh",
            script.to_str().unwrap(),
            dir.to_str().unwrap(),
        ],
    )
    .env("COOR_541_TEST_BIN", std::env::current_exe().unwrap())
    .stdout(Stdio::null())
    .spawn()
    .unwrap();

    let log = home.join("wrap").join("monitor.log");
    wait("channel server ready", || {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .contains("the channel server is ready")
    });
    wait("initial review-only notice over channel", || {
        std::fs::read_to_string(dir.join("events"))
            .unwrap_or_default()
            .contains("Preflight level: review-only")
    });

    // Next task hits WAIT (96%), is held, then delivered once usage drops to 10%.
    std::fs::write(dir.join("pct"), "96").unwrap();
    broker.push("boss", "w541c", "DIRECT gated channel task");
    wait("channel task preflight WAIT", || {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .contains("Current session 96% used: next try in 1 s")
    });
    assert!(
        !std::fs::read_to_string(dir.join("events"))
            .unwrap_or_default()
            .contains("gated channel task"),
        "WAIT must hold channel task"
    );

    std::fs::write(dir.join("pct"), "10").unwrap();
    wait("channel task arrives after WAIT", || {
        std::fs::read_to_string(dir.join("events"))
            .unwrap_or_default()
            .contains("gated channel task")
    });

    std::fs::write(dir.join("stop"), "").unwrap();
    let _ = finish(wrap);
    let _ = std::fs::remove_dir_all(&home);
}
