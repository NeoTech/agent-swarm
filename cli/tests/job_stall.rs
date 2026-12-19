//! `coor job start|end|list` of NeoTech/agent-swarm#420 over HTTP against the local route mock: the bodies, the log record on this host, and the refusals.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::routes::{health, home, ok, run, Mock};
use common::Broker;
use serde_json::{json, Value};

/// The files below `dir`, in each folder.
fn files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            found.extend(files(&entry.path()));
        } else {
            found.push(entry.path());
        }
    }
    found
}

#[test]
fn start_writes_the_record_after_the_broker_answer_and_end_removes_it() {
    let broker = Broker::start();
    let home = home(&broker);
    let records = home.join("jobwatch");
    let log = home.join("build.log").display().to_string();
    let start = ["job", "start", "--name", "gate-1", "--log", &log];

    let refusing = Mock::start(vec![health()]);
    assert_ne!(run(&home, &refusing, &start).code, Some(0));
    assert!(
        files(&records).is_empty(),
        "a refused start leaves no record"
    );

    let mock = Mock::start(vec![health(), ("/status", json!({"ended": true}))]);
    ok(&run(&home, &mock, &start), "Job gate-1 started.\n");
    assert_eq!(files(&records).len(), 1);
    ok(
        &run(&home, &mock, &["job", "end", "gate-1"]),
        "Job gate-1 ended.\n",
    );
    assert!(files(&records).is_empty());
    let bodies: Vec<Value> = mock
        .requests
        .lock()
        .unwrap()
        .iter()
        .map(|(_, body)| body.clone())
        .collect();
    assert_eq!(
        bodies,
        [
            json!({"op": "job_start", "name": "gate-1", "stall_min": 20}),
            json!({"op": "job_end", "name": "gate-1"}),
        ],
        "the log path stays on this host"
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_log_without_an_agent_id_is_refused_before_a_request() {
    let broker = Broker::start();
    let home = home(&broker);
    let config = home.join("config.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| !line.starts_with("agent_id"))
        .collect();
    std::fs::write(&config, kept.join("\n")).unwrap();
    let mock = Mock::start(vec![health(), ("/status", json!({}))]);
    let ran = run(
        &home,
        &mock,
        &["job", "start", "--name", "gate-1", "--log", "build.log"],
    );
    assert_ne!(ran.code, Some(0));
    assert!(
        ran.stderr.contains("--log needs an agent id"),
        "{}",
        ran.stderr
    );
    assert!(mock.lines().is_empty(), "{:?}", mock.lines());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn list_shows_the_jobs_and_refuses_bad_job_data() {
    let broker = Broker::start();
    let home = home(&broker);
    let list = |jobs: Value| {
        let mock = Mock::start(vec![
            health(),
            ("/presence", json!({"streams": [], "jobs": jobs})),
        ]);
        run(&home, &mock, &["job", "list"])
    };
    ok(&list(json!([])), "No running job.\n");
    let row = json!({"owner": "worker-one", "name": "gate-1", "started_at": "2026-12-17T10:00:00.000Z",
        "progress_at": null, "stall_min": null, "limit_min": 5, "stalled": true, "reason": "over_time"});
    let shown = list(json!([row]));
    assert_eq!(shown.code, Some(0), "{}", shown.stderr);
    assert!(
        shown.stdout.contains("stalled (over time)"),
        "{}",
        shown.stdout
    );
    for bad in [json!("none"), json!([{"owner": "worker-one"}])] {
        let ran = list(bad);
        assert_ne!(ran.code, Some(0), "{}", ran.stdout);
        assert!(ran.stdout.is_empty(), "{}", ran.stdout);
        assert!(ran.stderr.contains("invalid job data"), "{}", ran.stderr);
    }
    std::fs::remove_dir_all(home).unwrap();
}
