//! The fixture of the `coor monitor --release-on-hold` tests (NeoTech/agent-swarm#528): the monitor of the library in a thread, a seeded lease table and the reads of the mock broker; routes of docs/protocol.md (sections 7, 8 and 26).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use coor::credentials;
use coor::monitor::{self, MonitorOptions, Timings};
use coor::settings::{self, Overrides, Settings};
use serde_json::{json, Value};

use super::{wait_for, Broker, CHANNEL};

pub const ME: &str = "held-1";

/// An output that the test can read while the monitor runs.
#[derive(Clone, Default)]
pub struct Shared(Arc<Mutex<Vec<u8>>>);

impl Shared {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub fn load(home: &Path) -> Settings {
    let flags = Overrides {
        home: Some(home.to_string_lossy().into_owned()),
        ..Overrides::default()
    };
    settings::load(&flags, &|_| None).unwrap()
}

/// Start the monitor of the library in a thread. It ends with the test process.
pub fn start(home: &Path, release_on_hold: bool, heartbeat: Duration) -> (Shared, Shared) {
    start_from(home, release_on_hold, heartbeat, None)
}

/// As `start`, with `--from <seq>`: the monitor replays the messages after it.
pub fn start_from(
    home: &Path,
    release_on_hold: bool,
    heartbeat: Duration,
    from: Option<u64>,
) -> (Shared, Shared) {
    let settings = load(home);
    let token = credentials::load(&settings.home).unwrap();
    let options = MonitorOptions {
        release_on_hold,
        from,
        timings: Timings {
            heartbeat,
            backoff_min: Duration::from_millis(20),
            backoff_max: Duration::from_millis(80),
            connect: Duration::from_secs(5),
        },
        ..MonitorOptions::default()
    };
    let (out, diag) = (Shared::default(), Shared::default());
    let (mut out2, mut diag2) = (out.clone(), diag.clone());
    std::thread::spawn(move || {
        let _ = monitor::run(&settings, &token, &options, &mut out2, &mut diag2);
    });
    (out, diag)
}

/// The leases of the test: a work lease, a build slot and the review slot of
/// this agent, a work lease of a different agent, and `coordinator:main` of
/// the lead (its text HOLD still permits no release: only a typed command does).
pub fn seed(broker: &Broker) {
    let mut table = broker.state.leases.table.lock().unwrap();
    for (key, kind, holder) in [
        ("issue:7", "work", ME),
        ("file:build/x/1", "file", ME),
        ("review", "review", ME),
        ("issue:8", "work", "other-agent"),
        ("coordinator:main", "coordinator", "lead"),
    ] {
        table.insert(
            key.into(),
            json!({"key": key, "kind": kind, "holder": holder}),
        );
    }
}

pub fn keys(broker: &Broker) -> Vec<String> {
    let table = broker.state.leases.table.lock().unwrap();
    table.keys().cloned().collect()
}

pub fn lease_calls(broker: &Broker) -> Vec<String> {
    broker.state.leases.calls.lock().unwrap().clone()
}

pub fn statuses(broker: &Broker) -> Vec<Value> {
    broker.state.statuses.lock().unwrap().clone()
}

/// The request line of each DELETE of a lease.
pub fn deletes(broker: &Broker) -> Vec<String> {
    let lines = broker.state.request_lines.lock().unwrap();
    lines
        .iter()
        .filter(|line| line.starts_with("DELETE "))
        .cloned()
        .collect()
}

/// Store a text message with a broker time in the future: the monitor takes
/// the earlier of it and its clock, so the HOLD is fresh (the mock broker
/// stamps a fixed past time).
pub fn push(broker: &Broker, from: &str, to: &str, body: &str) -> u64 {
    broker.push_raw(json!({
        "v": 1, "channel": CHANNEL, "ts": "2099-01-01T00:00:00.000Z",
        "kind": "msg", "from": from, "to": to, "body": body,
        "may_freeze": body.contains("FREEZE")
    }))
}

/// Store a typed command to all with no arguments (`hold`, `freeze`, ...),
/// with a broker time in the future as `push`. The broker accepts a command
/// only from a sender that may send one.
pub fn push_command(broker: &Broker, from: &str, cmd: &str) -> u64 {
    broker.push_raw(json!({
        "v": 1, "channel": CHANNEL, "ts": "2099-01-01T00:00:00.000Z", "kind": "command",
        "from": from, "to": "all", "body": cmd, "command": {"cmd": cmd, "args": []}
    }))
}

/// The short heartbeat of these tests: only a heartbeat releases a lease.
pub const BEAT: Duration = Duration::from_millis(100);

/// Wait until the broker got `count` more heartbeats.
pub fn more_heartbeats(broker: &Broker, count: usize) {
    let beats = broker.state.heartbeats.load(Ordering::SeqCst);
    wait_for("more heartbeats", || {
        broker.state.heartbeats.load(Ordering::SeqCst) >= beats + count
    });
}

pub fn record(home: &Path) -> PathBuf {
    let settings = load(home);
    coor::watch::record_path(&settings.home, &settings.channel, ME)
}

pub const ALL_KEYS: [&str; 5] = [
    "coordinator:main",
    "file:build/x/1",
    "issue:7",
    "issue:8",
    "review",
];
/// The leases after a release: the work lease and the build slot of the agent are gone.
pub const LEFT: [&str; 3] = ["coordinator:main", "issue:8", "review"];
