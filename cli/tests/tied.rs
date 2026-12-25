//! A coor process that a test starts ends with that test (NeoTech/agent-swarm#664): after a panic, and on Linux also after a SIGKILL of the test process.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::agent_run::{alive, Agent};
use common::{wait_for, Broker};

#[test]
fn a_test_that_panics_leaves_no_monitor() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    let (send, pid) = std::sync::mpsc::channel();
    let failed = std::thread::spawn(move || {
        let child = common::run::coor_command(&home, &["monitor"]).spawn();
        let child = common::tied::Started::from(child.unwrap());
        send.send(child.id().to_string()).unwrap();
        panic!("the failure of a test (this panic is expected)");
    });
    assert!(failed.join().is_err());
    let pid = pid.recv().unwrap();
    wait_for("the end of the monitor", || !alive(&pid));
}

/// The body of the test process that the next test kills: with the variable,
/// it starts one loop with a session, writes the process ids and waits.
#[test]
fn a_test_process_with_a_loop() {
    let Some(out) = std::env::var_os("COOR_664_PIDS") else {
        return;
    };
    let agent = Agent::new("claude", &[]);
    let child = agent.spawn(&[], "hang");
    let (tool, sleeper) = agent.session_pids();
    let new = std::path::Path::new(&out).with_extension("new");
    std::fs::write(&new, format!("{}\n{tool}\n{sleeper}\n", child.id())).unwrap();
    std::fs::rename(&new, &out).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(60));
}

/// No `Drop` runs after a SIGKILL. The system ends the loop, and the watchdog
/// of the loop ends the session.
#[cfg(target_os = "linux")]
#[test]
fn a_killed_test_process_leaves_no_loop_and_no_session() {
    let out = std::env::temp_dir().join(format!("coor-664-{}", common::unique()));
    let mut test = std::process::Command::new(std::env::current_exe().unwrap());
    test.args(["--exact", "a_test_process_with_a_loop"])
        .env("COOR_664_PIDS", &out)
        .stdout(std::process::Stdio::null());
    common::tied::tie(&mut test);
    let mut test = common::tied::Started::from(test.spawn().unwrap());
    wait_for("the process ids", || out.exists());
    let pids = std::fs::read_to_string(&out).unwrap();
    let pids: Vec<&str> = pids.lines().collect();
    assert_eq!(pids.len(), 3, "{pids:?}");
    assert!(pids.iter().all(|pid| alive(pid)), "{pids:?}");
    test.kill().unwrap();
    test.wait().unwrap();
    for (what, pid) in ["the loop", "the tool", "the sleeper"].iter().zip(pids) {
        wait_for(what, || !alive(pid));
    }
    std::fs::remove_file(&out).unwrap();
}
