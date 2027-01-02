//! The fake tools of the preflight tests of `coor wrap` (NeoTech/agent-swarm#541): a claude-like tool in a pseudo-terminal, a usage script with a percent that the test sets, and a channel client over the MCP stdio transport.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::run::coor_command_at;
use super::tied::{tie, Started};
use super::Broker;

const TOOL: &str = include_str!("../../src/wrap/pty_tool.sh");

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

pub fn wait(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(25), "timeout: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn setup(agent: &str, initial_pct: &str) -> (Broker, PathBuf, PathBuf) {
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

pub fn spawn_wrap(home: &Path, dir: &Path) -> Started {
    spawn_wrap_at(env!("CARGO_BIN_EXE_coor").as_ref(), home, dir)
}

/// [`spawn_wrap`] with a copy of the coor binary.
pub fn spawn_wrap_at(exe: &Path, home: &Path, dir: &Path) -> Started {
    let script = dir.join("start_tool.sh");
    let mut command = coor_command_at(
        exe,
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
    command.spawn().unwrap().into()
}

const FAKE_CHANNEL_CLAUDE: &str = r#"#!/bin/sh
dir="$1"; shift
printf '%s\n' "$@" > "$dir/args"
COOR_541_DIR="$dir" "$COOR_541_TEST_BIN" --exact fake_claude_channel_client --nocapture -q \
  --test-threads=1 >/dev/null 2>"$dir/client.err" &
exec sh "$dir/tool.sh" "$dir" plain
"#;

/// The body of the test `fake_claude_channel_client` of a test binary: with
/// the variable of [`FAKE_CHANNEL_CLAUDE`], it is the MCP client of the tool.
pub fn channel_client() {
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

/// Start `coor wrap` with the channel delivery. The test binary must have
/// the test `fake_claude_channel_client`.
pub fn spawn_channel_wrap(home: &Path, dir: &Path) -> Started {
    spawn_channel_wrap_at(env!("CARGO_BIN_EXE_coor").as_ref(), home, dir)
}

/// [`spawn_channel_wrap`] with a copy of the coor binary.
pub fn spawn_channel_wrap_at(exe: &Path, home: &Path, dir: &Path) -> Started {
    let script = dir.join("channel_tool.sh");
    std::fs::write(&script, FAKE_CHANNEL_CLAUDE).unwrap();
    let words = [
        "wrap",
        "--tool",
        "claude",
        "--deliver",
        "channel",
        "--",
        "sh",
    ];
    let paths = [script.to_str().unwrap(), dir.to_str().unwrap()];
    coor_command_at(exe, home, &[&words[..], &paths[..]].concat())
        .env("COOR_541_TEST_BIN", std::env::current_exe().unwrap())
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
        .into()
}
