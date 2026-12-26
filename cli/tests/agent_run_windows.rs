//! `coor agent init`, `new`, `run` and `service` on Windows (NeoTech/agent-swarm#676): the files, one round, each kind of stop, the start of a new build and a real entry of the Task Scheduler, against the local test broker and a fake tool.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![cfg(windows)]

mod common;

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use common::agent_windows::{alive, Agent};
use common::run;
use common::tied::Started;

/// Each process of a session is gone.
fn assert_ended(agent: &Agent, pids: &[String; 2]) {
    agent.wait("the end of the session processes", 20, || {
        !pids.iter().any(|pid| alive(pid))
    });
}

fn start(agent: &Agent) -> Started {
    agent.loop_command().spawn().unwrap().into()
}

/// A lease that the session took and did not release.
fn take_lease(agent: &Agent) {
    let take = run::coor(&agent.root().join("coor"), &["lease", "take", "7"]);
    assert_eq!(take.code, Some(0), "{}", take.stderr);
}

#[test]
fn init_makes_the_folder_and_a_second_run_changes_nothing() {
    let agent = Agent::bare();
    let first = agent.make("init", &[]);
    assert_eq!(first.code, Some(0), "{}\n{}", first.stdout, first.stderr);
    let root = agent.root();
    for part in ["inbox.d", "runs", "coor", "Camcraft/.git"] {
        assert!(root.join(part).is_dir(), "{part}");
    }
    let env = std::fs::read_to_string(root.join("agent.env")).unwrap();
    assert!(!env.contains('\\'), "{env}");
    assert!(env.contains("/Camcraft\n"), "{env}");
    let token = agent.broker.token();
    assert!(!env.contains(token) && !first.stdout.contains(token));
    let second = agent.run(&["init", &agent.name]);
    assert_eq!(second.code, Some(0), "{}", second.stderr);
    let same = format!("agent {}: nothing to change", agent.name);
    assert!(second.stdout.contains(&same), "{}", second.stdout);
    let check = agent.run(&["init", &agent.name, "--check"]);
    assert_eq!(check.code, Some(0), "{}\n{}", check.stdout, check.stderr);
}

#[test]
fn new_makes_a_headless_agent_and_refuses_a_wrapped_one() {
    let agent = Agent::bare();
    let wrap = agent.run(&["new", &agent.name, "--mode", "wrap", "--tool", "claude"]);
    assert_eq!(wrap.code, Some(2));
    assert!(
        wrap.stderr.contains("not supported on Windows"),
        "{}",
        wrap.stderr
    );
    assert!(!agent.root().exists());
    let made = agent.make("new", &["--mode", "headless"]);
    assert_eq!(made.code, Some(0), "{}\n{}", made.stdout, made.stderr);
    assert!(agent.root().join("agent.env").is_file());
    let list = agent.run(&["list"]);
    assert!(
        list.stdout.contains(&agent.name) && list.stdout.contains("headless"),
        "{}",
        list.stdout
    );
}

/// The preflight is on: its line shows the memory and the disk of Windows.
#[test]
fn a_round_runs_the_preflight_and_one_session_in_the_clone() {
    let agent = Agent::new();
    agent.set_env(&[("PREFLIGHT", "on")]);
    let config = agent.root().join("coor").join("config.toml");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(
        "\n[preflight]\nmin_disk_gb = 0\nmin_memory_mb = 0\n\
         \n[preflight.usage.claude]\nformat = \"used-lines\"\nunknown_action = \"full\"\ncommand = [\"cmd\", \"/c\", \"exit 0\"]\n",
    );
    std::fs::write(&config, text).unwrap();
    let ran = agent.run(&["run", &agent.name, "--rounds", "1"]);
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stderr, agent.log());
    let checks = std::fs::read_to_string(agent.root().join("runs").join("preflight.err")).unwrap();
    assert!(checks.contains("MB available"), "{checks}");
    assert!(checks.contains("GB free"), "{checks}");
    assert!(checks.contains("not measured"), "the load: {checks}");
    // The preflight that init prints asks the tool for its usage too.
    let (usage, calls): (Vec<String>, Vec<String>) = agent
        .calls()
        .into_iter()
        .partition(|call| call.ends_with("\n-p\n/usage"));
    assert_eq!(usage.len(), 1, "{usage:?}");
    assert_eq!(calls.len(), 1, "{calls:?}\n{}", agent.log());
    let call = &calls[0];
    assert!(
        call.contains("stdin=0") && call.contains("\\Camcraft\n"),
        "{call}"
    );
    assert!(call.contains("You are the headless agent"), "{call}");
    let log = agent.log();
    assert!(log.contains("RESULT: DONE fake claude"), "{log}");
}

#[test]
fn a_stop_request_ends_the_session_tree_and_releases_the_lease() {
    let agent = Agent::new();
    agent.hang();
    let mut child = start(&agent);
    let pids = agent.session_pids();
    take_lease(&agent);
    std::fs::write(agent.root().join("loop.end"), "").unwrap();
    agent.wait("the end of the loop", 30, || {
        agent.log().contains("end: SIGTERM")
    });
    assert_eq!(child.wait().unwrap().code(), Some(0));
    assert_ended(&agent, &pids);
    let log = agent.log();
    assert!(log.contains("exit stopped"), "{log}");
    assert!(log.contains("released the lease issue:7"), "{log}");
}

#[test]
fn ctrl_break_ends_the_session_tree_and_releases_the_lease() {
    use windows_sys::Win32::System::Console::{GenerateConsoleCtrlEvent, CTRL_BREAK_EVENT};
    use windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP;
    let agent = Agent::new();
    agent.hang();
    let mut command = agent.loop_command();
    command.creation_flags(CREATE_NEW_PROCESS_GROUP);
    let mut child = Started::from(command.spawn().unwrap());
    let pids = agent.session_pids();
    take_lease(&agent);
    // SAFETY: the call has no pointer. The group is the loop of this test.
    let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, child.id()) };
    assert_ne!(sent, 0, "{}", std::io::Error::last_os_error());
    agent.wait("the end of the loop", 30, || {
        agent.log().contains("end: SIGINT")
    });
    assert_eq!(child.wait().unwrap().code(), Some(0));
    assert_ended(&agent, &pids);
    let log = agent.log();
    assert!(log.contains("released the lease issue:7"), "{log}");
}

/// A kill gives no process time for a cleanup: Windows closes the jobs.
#[test]
fn a_kill_of_the_parent_ends_the_loop_and_the_session_tree() {
    let agent = Agent::new();
    agent.hang();
    let mut child = start(&agent);
    let pids = agent.session_pids();
    child.kill().unwrap();
    child.wait().unwrap();
    assert_ended(&agent, &pids);
    // The loop is gone too: a new one gets the lock.
    std::fs::remove_file(agent.fake.join("hang")).unwrap();
    agent.wait("the lock", 20, || {
        agent.run(&["run", &agent.name, "--rounds", "1"]).code == Some(0)
    });
}

#[test]
fn the_loop_starts_a_new_build_with_the_same_options() {
    let agent = Agent::new();
    std::fs::write(agent.root().join("STOP"), "by hand\n").unwrap();
    let mut child = start(&agent);
    agent.wait("the pause", 30, || {
        agent.log().contains("pause: the STOP file")
    });
    // As scripts/install.ps1: the running program moves away.
    let exe = agent.bin.join("coor.exe");
    std::fs::rename(&exe, agent.bin.join("coor.exe.old")).unwrap();
    std::fs::copy(agent.bin.join("claude.exe"), &exe).unwrap();
    let restarted = agent.fake.join("restarted");
    agent.wait("the new build", 60, || restarted.exists());
    assert_eq!(child.wait().unwrap().code(), Some(0));
    let words = std::fs::read_to_string(&restarted).unwrap();
    assert_eq!(words, format!("agent run {} --inner", agent.name));
}

fn task(agent: &Agent, words: &[&str]) -> bool {
    let name = format!("coor-agent-{}", agent.name);
    let mut command = Command::new("schtasks");
    command.arg(words[0]).args(["/TN", &name]).args(&words[1..]);
    command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// A failed test leaves no task.
struct Task<'a>(&'a Agent);

impl Drop for Task<'_> {
    fn drop(&mut self) {
        task(self.0, &["/End"]);
        task(self.0, &["/Delete", "/F"]);
    }
}

#[test]
fn the_service_is_a_task_that_runs_the_loop_until_remove() {
    let agent = Agent::new();
    agent.hang();
    let _task = Task(&agent);
    let service = |action: &str| agent.run(&["service", action, &agent.name]);
    let missing = service("check");
    assert_eq!(missing.code, Some(1), "{}", missing.stderr);

    let install = service("install");
    assert_eq!(
        install.code,
        Some(0),
        "{}\n{}",
        install.stdout,
        install.stderr
    );
    assert!(task(&agent, &["/Query"]));
    let pids = agent.session_pids();
    let check = service("check");
    assert_eq!(check.code, Some(0), "{}\n{}", check.stdout, check.stderr);
    assert!(check.stdout.contains("no drift"), "{}", check.stdout);
    let again = service("install");
    assert!(
        again.stdout.contains("has nothing to change"),
        "{}\n{}",
        again.stdout,
        again.stderr
    );
    take_lease(&agent);

    let remove = service("remove");
    assert_eq!(remove.code, Some(0), "{}\n{}", remove.stdout, remove.stderr);
    assert!(!task(&agent, &["/Query"]));
    assert_ended(&agent, &pids);
    let log = agent.log();
    assert!(log.contains("end: SIGTERM"), "{log}");
    assert!(log.contains("released the lease issue:7"), "{log}");
    assert!(agent.root().join("agent.env").is_file());
    let gone = service("remove");
    assert!(gone.stdout.contains("no service"), "{}", gone.stdout);
}
