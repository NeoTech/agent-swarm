//! End-to-end tests of preflight pace checks in `coor wrap` (NeoTech/agent-swarm#541) with the mock broker of tests/common and a fake tool in a pseudo-terminal. Unix only, no network.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![cfg(all(unix, feature = "wrap"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use common::run::{coor_command, finish};
use common::wrap_fake::{setup, spawn_channel_wrap, spawn_wrap, wait};
use serde_json::json;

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
    let mut wrap: common::tied::Started = coor_command(&home, &[&words[..], &paths[..]].concat())
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
        .into();
    let log = home.join("wrap").join("monitor.log");
    let read = || std::fs::read_to_string(&log).unwrap_or_default();
    wait("the start is held", || read().contains("start held"));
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

/// The channel client of the fake claude: this test binary is that program.
#[test]
fn fake_claude_channel_client() {
    common::wrap_fake::channel_client();
}

#[test]
fn channel_mode_delivers_review_only_notice_and_gates_tasks_on_wait() {
    let (broker, home, dir) = setup("w541c", "88");
    let wrap = spawn_channel_wrap(&home, &dir);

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
