//! Host snapshots of NeoTech/agent-swarm#364: measure this host into a fixed schema (no free text), keep an opaque host label, read the usage of the agent's own tool from its last `coor preflight`; wire format in docs/protocol.md, section 29; process names from POSIX `ps -A -o comm=` and Windows `tasklist /FO CSV /NH`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::channel::Channel;
use crate::error::CoorError;
use crate::preflight::Outcome;
use crate::preflight_checks::{run_limited, Host, PROBE_TIMEOUT};
use crate::preflight_note::ENDPOINT_STATES;
use crate::preflight_tool::Tool;
use crate::settings::{self, Settings};
use crate::usage_windows::{snapshot_windows, usage_summary, WindowRecord};
pub use crate::usage_windows::{worst_reading, UsageNote};

/// Keep the preflight result of the agent for its host snapshot (#364): the snapshot reads the
/// usage of its own tool from this record. `broker` is the settings of the broker report; without
/// it the settings load again. No agent id: nothing to keep. A failed write is one `preflight:`
/// line; the result stands.
pub fn save_preflight(
    home: &Path,
    broker: Option<Settings>,
    flags: &settings::Overrides,
    env: &dyn Fn(&str) -> Option<String>,
    outcome: &Outcome,
    note: Option<&UsageNote>,
    endpoint: Option<&'static str>,
) {
    let Some(own) = broker.or_else(|| settings::load(flags, env).ok()) else {
        return;
    };
    let Some(agent) = own.agent_id.as_deref() else {
        return;
    };
    let mut record = UsageRecord {
        endpoint: endpoint.map(str::to_owned),
        ..usage_record(outcome, note, Timestamp::now())
    };
    // A local model has no sub, whatever tool the preflight resolved: its profile has no window
    // (`[]`, shown as `local`) and no tool reading, not a missing reading (#374).
    if endpoint.is_some() {
        record.tool = None;
        record.percent = None;
        record.resets_at = None;
        record.windows = Some(Vec::new());
    }
    if let Err(err) = write_usage(&usage_path(home, &own.channel, agent), &record) {
        eprintln!("preflight: {err}");
    }
}

/// The file of the random host label, when `[host] label` is not set.
pub const LABEL_FILE: &str = "host-label";
/// The capacity levels of the snapshot (the `STATUS` levels of a fleet).
pub const CAPACITY_LEVELS: [&str; 4] = ["none", "review-only", "one-build", "full"];

/// The `[host]` table of config.toml.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HostConfig {
    /// An opaque label: 1 to 32 of a-z, 0-9 and `-`. Never a host name.
    pub label: Option<String>,
    /// The build slots of this host: the most `cargo` and `rustc` processes at one time.
    pub build_limit: Option<u64>,
    /// The declared capacity level. Without it, the last preflight result gives the level.
    pub capacity: Option<String>,
    /// `false`: `coor monitor` sends no snapshot. A poll still gets a clear answer.
    pub report: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct HostFile {
    #[serde(default)]
    host: HostConfig,
}

/// True for an opaque label. A dot, a slash and a capital letter are refused: no host name, path or token fits.
pub fn is_label(text: &str) -> bool {
    let bytes = text.as_bytes();
    (1..=32).contains(&bytes.len())
        && bytes[0] != b'-'
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// Read and check the `[host]` table. A missing file gives the defaults.
pub fn load_config(home: &Path) -> Result<HostConfig, CoorError> {
    let path = home.join(settings::CONFIG_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => {
            return Err(CoorError::Config(format!(
                "cannot read {}: {err}",
                path.display()
            )))
        }
    };
    let bad = |why: String| CoorError::Config(format!("{}: [host] {why}", path.display()));
    let file: HostFile = toml::from_str(&text).map_err(|err| bad(err.message().to_string()))?;
    let config = file.host;
    if config
        .label
        .as_deref()
        .is_some_and(|label| !is_label(label))
    {
        return Err(bad(
            "label must be 1 to 32 of a-z, 0-9 and - (an opaque label, not a host name)".into(),
        ));
    }
    if config.build_limit == Some(0) {
        return Err(bad("build_limit must be 1 or more".into()));
    }
    if let Some(level) = config.capacity.as_deref() {
        if !CAPACITY_LEVELS.contains(&level) {
            return Err(bad(format!(
                "capacity must be one of {}",
                CAPACITY_LEVELS.join(", ")
            )));
        }
    }
    Ok(config)
}

/// The label of this host: `[host] label`, else the random label in `<home>/host-label`, made on first use.
pub fn host_label(home: &Path, config: &HostConfig) -> Result<String, CoorError> {
    if let Some(label) = &config.label {
        return Ok(label.clone());
    }
    let path = home.join(LABEL_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) if is_label(text.trim()) => return Ok(text.trim().to_owned()),
        Ok(_) => {
            return Err(CoorError::Config(format!(
                "{} does not hold an opaque label; delete it to make a new one",
                path.display()
            )))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(CoorError::Io(format!(
                "cannot read {}: {err}",
                path.display()
            )))
        }
    }
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes)
        .map_err(|err| CoorError::Io(format!("no random source for the host label: {err}")))?;
    let label = format!(
        "h-{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    );
    std::fs::write(&path, format!("{label}\n"))
        .map_err(|err| CoorError::Io(format!("cannot write {}: {err}", path.display())))?;
    Ok(label)
}

/// The last preflight result of one agent: its capacity and the usage of its own tool (#358, #364).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageRecord {
    /// `full`, `review-only` or `none` (a WAIT).
    pub capacity: String,
    /// The tool that preflight resolved, or `None` when it read no usage.
    pub tool: Option<String>,
    pub percent: Option<f64>,
    pub resets_at: Option<String>,
    pub measured_at: String,
    /// The endpoint state of a local model (#355): `up` or `down` only, never its `host:port`.
    #[serde(default)]
    pub endpoint: Option<String>,
    /// The usage windows of the tool (#374). `None`: no tool was resolved (an old record, or no
    /// reading); `Some([])`: a local model with no window.
    #[serde(default)]
    pub windows: Option<Vec<WindowRecord>>,
}

/// `<home>/host-usage-<owner>.<repo>-<agent>.json`: agents that share a home keep apart.
pub fn usage_path(home: &Path, channel: &Channel, agent: &str) -> PathBuf {
    home.join(format!(
        "host-usage-{}-{agent}.json",
        channel.key().replacen('/', ".", 1)
    ))
}

pub(crate) fn seconds(time: Timestamp) -> String {
    Timestamp::from_second(time.as_second())
        .unwrap_or(time)
        .to_string()
}

/// The record of one preflight result.
pub fn usage_record(outcome: &Outcome, note: Option<&UsageNote>, now: Timestamp) -> UsageRecord {
    let capacity = match outcome {
        Outcome::Ready(level) => level.word(),
        Outcome::Wait { .. } => "none",
    };
    UsageRecord {
        capacity: capacity.into(),
        tool: note.map(|n| n.tool.name().to_owned()),
        percent: note
            .and_then(|n| n.used)
            .map(|used| (used * 10.0).round() / 10.0),
        resets_at: note.and_then(|n| n.reset).map(seconds),
        measured_at: seconds(now),
        endpoint: None,
        windows: note.map(|n| n.windows.clone()),
    }
}

/// Write the record (a temporary file, then a rename). A failure is a diagnostic for the caller.
pub fn write_usage(path: &Path, record: &UsageRecord) -> Result<(), CoorError> {
    let text = serde_json::to_string(record)
        .map_err(|err| CoorError::Io(format!("cannot encode the usage record: {err}")))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|err| CoorError::Io(format!("cannot write {}: {err}", path.display())))
}

/// Read the record. A missing or bad file gives `None`: the snapshot then has no usage.
pub fn read_usage(path: &Path) -> Option<UsageRecord> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// The process facts that leave the host: two counts, never a name or a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Processes {
    /// Running `cargo` and `rustc` processes.
    pub builds: u64,
    /// The self-hosted GitHub runner: `busy` (a job runs), `idle` or `none`.
    pub runner: &'static str,
}

/// Count the processes of `ps -A -o comm=` (one name or path per line) or of `tasklist /FO CSV /NH`.
pub fn parse_processes(text: &str) -> Processes {
    let (mut builds, mut listener, mut worker) = (0, false, false);
    for line in text.lines() {
        let first = line
            .split("\",")
            .next()
            .unwrap_or(line)
            .trim()
            .trim_matches('"');
        let base = first.rsplit(['/', '\\']).next().unwrap_or(first);
        let name = base
            .strip_suffix(".exe")
            .unwrap_or(base)
            .to_ascii_lowercase();
        match name.as_str() {
            "cargo" | "rustc" => builds += 1,
            "runner.listener" => listener = true,
            "runner.worker" => worker = true,
            _ => {}
        }
    }
    let runner = match (worker, listener) {
        (true, _) => "busy",
        (false, true) => "idle",
        (false, false) => "none",
    };
    Processes { builds, runner }
}

/// The process table of this host, or `None` when the tool fails.
fn process_table() -> Option<String> {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("tasklist");
        command.args(["/FO", "CSV", "/NH"]);
        command
    } else {
        let mut command = Command::new("ps");
        command.args(["-A", "-o", "comm="]);
        command
    };
    command.stderr(Stdio::null());
    let ran = run_limited(&mut command, PROBE_TIMEOUT).ok()?;
    ran.status.filter(|s| s.success()).map(|_| ran.stdout)
}

/// Everything one snapshot is made from. Tests give fixed values.
#[derive(Debug, Clone, PartialEq)]
pub struct Inputs {
    pub label: String,
    pub host: Host,
    pub processes: Option<Processes>,
    pub config: HostConfig,
    pub usage: Option<UsageRecord>,
    pub now: Timestamp,
    pub reply_to: Option<u64>,
}

/// The snapshot body of `POST .../host`. Each value is a number, a fixed word, a checked time or null.
pub fn snapshot(inputs: &Inputs) -> Value {
    let usage = inputs.usage.as_ref();
    // The record is a local file: each value is checked again, so a damaged record gives no
    // usage instead of a snapshot that the broker refuses. A time goes out in the one form of seconds().
    let time = |text: &str| text.parse::<Timestamp>().ok().map(seconds);
    let usage_value = usage.and_then(|record| {
        let tool = record.tool.as_deref().filter(|t| Tool::parse(t).is_some())?;
        let resets_at = match record.resets_at.as_deref() {
            Some(text) => Some(time(text)?),
            None => None,
        };
        let measured_at = time(&record.measured_at)?;
        let percent = record.percent.filter(|p| p.is_finite() && (0.0..=100.0).contains(p))?;
        Some(json!({"tool": tool, "percent": percent, "resets_at": resets_at, "measured_at": measured_at}))
    });
    let capacity = inputs
        .config
        .capacity
        .clone()
        .or_else(|| usage.map(|record| record.capacity.clone()))
        .filter(|level| CAPACITY_LEVELS.contains(&level.as_str()));
    json!({
        "host": inputs.label,
        "measured_at": seconds(inputs.now),
        "load_1m": inputs.host.load.map(|load| (load * 100.0).round() / 100.0),
        "cores": inputs.host.cpus.max(1),
        "memory_free_mb": inputs.host.memory_mb,
        "disk_free_mb": inputs.host.disk_bytes.map(|bytes| bytes / 1_000_000),
        "builds": inputs.processes.map(|p| p.builds),
        "build_limit": inputs.config.build_limit,
        "runner": inputs.processes.map(|p| p.runner),
        "usage": usage_value,
        // Issue #374: each usage window; `null` without a tool reading, `[]` for a local model.
        "windows": usage.and_then(|r| r.windows.as_deref()).map(snapshot_windows),
        "capacity": capacity,
        // Issue #355: the endpoint state word of a local model; a damaged record gives null.
        "endpoint": usage.and_then(|r| r.endpoint.as_deref()).filter(|s| ENDPOINT_STATES.contains(s)),
        "reply_to": inputs.reply_to,
    })
}

/// Measure this host now.
pub fn measure(
    home: &Path,
    channel: &Channel,
    agent: &str,
    reply_to: Option<u64>,
) -> Result<Value, CoorError> {
    let config = load_config(home)?;
    let inputs = Inputs {
        label: host_label(home, &config)?,
        host: Host::measure(),
        processes: process_table().map(|text| parse_processes(&text)),
        usage: read_usage(&usage_path(home, channel, agent)),
        config,
        now: Timestamp::now(),
        reply_to,
    };
    Ok(snapshot(&inputs))
}

/// True when `config.toml` does not turn the heartbeat snapshot off.
pub fn reports(home: &Path) -> Result<bool, CoorError> {
    Ok(load_config(home)?.report.unwrap_or(true))
}

/// One line of a snapshot for a person: `host h-1a2b load 1.50/8 ...`. Only fixed words and numbers.
pub fn summary(view: &Value) -> String {
    let number = |key: &str| match &view[key] {
        Value::Null => "-".to_owned(),
        value => value.to_string(),
    };
    let usage = usage_summary(view);
    let mut line = format!(
        "host {} load {}/{} mem {} MB disk {} MB builds {}/{} runner {} usage {} capacity {}",
        view["host"].as_str().unwrap_or("-"),
        number("load_1m"),
        number("cores"),
        number("memory_free_mb"),
        number("disk_free_mb"),
        number("builds"),
        number("build_limit"),
        view["runner"].as_str().unwrap_or("-"),
        usage,
        view["capacity"].as_str().unwrap_or("-"),
    );
    if let Some(flags) = view["flags"].as_array().filter(|f| !f.is_empty()) {
        let words: Vec<&str> = flags.iter().filter_map(Value::as_str).collect();
        line.push_str(&format!(" [{}]", words.join(", ")));
    }
    line
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
