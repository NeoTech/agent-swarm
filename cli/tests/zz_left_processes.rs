//! The end of the suite (NeoTech/agent-swarm#664): `cargo test` runs the test programs in the order of their names, so this one is last. It names each coor process of this build that an ended test left; process list from the POSIX `ps` utility.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::process::Command;
use std::time::{Duration, Instant};

/// The lines of `ps -o ppid=,pid=,etime=,args=` with a process of `exe` that
/// has lost its parent. A process with a parent belongs to a run that is in
/// progress, for example the Worker suite in a different terminal.
fn left(ps: &str, exe: &str) -> Vec<String> {
    let parents: Vec<&str> = ps
        .lines()
        .filter(|line| {
            let mut words = line.split_whitespace().skip(1);
            let pid = words.next().unwrap_or("");
            // A user service manager takes the processes with no parent, as process 1 does.
            pid == "1" || words.nth(1).is_some_and(|w| w.ends_with("/systemd"))
        })
        .filter_map(|line| line.split_whitespace().nth(1))
        .collect();
    ps.lines()
        .filter(|line| {
            let mut words = line.split_whitespace();
            words.next().is_some_and(|ppid| parents.contains(&ppid)) && words.nth(2) == Some(exe)
        })
        .map(|line| line.trim().to_string())
        .collect()
}

#[test]
fn only_a_process_of_this_build_with_no_parent_is_left() {
    let ps = "    0     1    10:00 /sbin/init splash\n\
              \x20   1   700    09:00 /usr/lib/systemd/systemd --user\n\
              \x20 700   801 01-20:00:00 /t/debug/coor agent run bot\n\
              \x20   1   802    08:00 /t/debug/coor monitor\n\
              \x20 900   803    00:01 /t/debug/coor monitor\n\
              \x20 700   804    08:00 /home/a/.local/bin/coor monitor\n\
              \x20 700   900    00:02 node --test\n";
    let found = left(ps, "/t/debug/coor");
    assert_eq!(
        found,
        [
            "700   801 01-20:00:00 /t/debug/coor agent run bot",
            "1   802    08:00 /t/debug/coor monitor"
        ]
    );
}

#[test]
fn no_coor_process_of_the_suite_is_left() {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let out = Command::new("ps")
            .args(["-A", "-ww", "-o", "ppid=,pid=,etime=,args="])
            .output()
            .unwrap();
        assert!(out.status.success(), "ps: {}", out.status);
        let ps = String::from_utf8_lossy(&out.stdout);
        let found = left(&ps, env!("CARGO_BIN_EXE_coor"));
        if found.is_empty() {
            return;
        }
        assert!(
            Instant::now() < end,
            "a test of this run or of an earlier run left these processes \
             (parent, process, age, command); end them with kill:\n{}",
            found.join("\n")
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}
