//! The session watch file of NeoTech/agent-swarm#387: `coor status set session --watch <file>` keeps the path on this host, `coor monitor` reads the size and the mtime of the file at each heartbeat and sends the age of the last growth (never the path) to the broker; POSIX `stat` metadata via std::fs, wire format in docs/protocol.md, section 26.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::channel::Channel;
use crate::error::CoorError;
use crate::http::Client;
use crate::settings::{self, Settings};

/// The default stall limit in minutes (the broker has the same default).
pub const DEFAULT_STALL_MIN: u64 = 20;
/// The largest stall limit in minutes (one day, the broker limit).
pub const MAX_STALL_MIN: u64 = 24 * 60;
/// The monitor reports at each heartbeat (5 minutes), so a limit below that shows a false stall.
pub const MIN_STALL_MIN: u64 = 5;
/// The longest path that `--watch` accepts.
const MAX_PATH: usize = 4096;

/// The `[watch]` table of config.toml.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchConfig {
    /// Minutes without growth after which the broker marks the session as stalled; 0 turns the rule off.
    stall_minutes: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
struct WatchFile {
    #[serde(default)]
    watch: WatchConfig,
}

/// The stall limit of `[watch] stall_minutes` in `config.toml`: 20 without it, 0 for off.
pub fn stall_minutes(home: &Path) -> Result<u64, CoorError> {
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
    let bad = |why: String| CoorError::Config(format!("{}: [watch] {why}", path.display()));
    let file: WatchFile = toml::from_str(&text).map_err(|err| bad(err.message().to_string()))?;
    let minutes = file.watch.stall_minutes.unwrap_or(DEFAULT_STALL_MIN);
    if minutes != 0 && !(MIN_STALL_MIN..=MAX_STALL_MIN).contains(&minutes) {
        return Err(bad(format!(
            "stall_minutes must be {MIN_STALL_MIN} to {MAX_STALL_MIN} (0 turns the rule off)"
        )));
    }
    Ok(minutes)
}

/// The file that keeps the watch path of one agent on one channel. The path never leaves this host.
pub fn record_path(home: &Path, channel: &Channel, agent: &str) -> PathBuf {
    let name = format!("watch-{}-{agent}.txt", channel.key().replacen('/', ".", 1));
    crate::session_folders::state_file(home, &name)
}

/// The absolute form of a `--watch` path, from the folder of the caller. A control character, an empty
/// path or a very long path is a usage error. The file need not exist yet.
pub fn absolute(value: &str) -> Result<String, CoorError> {
    let bad = |why: &str| CoorError::Usage(format!("--watch {why}"));
    if value.is_empty() || value.chars().any(char::is_control) {
        return Err(bad("needs a path with no control character"));
    }
    let path = std::path::absolute(value).map_err(|err| bad(&format!("path: {err}")))?;
    let text = path
        .to_str()
        .ok_or_else(|| bad("needs a path in UTF-8"))?
        .to_owned();
    if text.len() > MAX_PATH {
        return Err(bad("path is too long"));
    }
    Ok(text)
}

/// Keep the watch path. A failed write is an error for the caller.
pub fn save(record: &Path, file: &str) -> Result<(), CoorError> {
    let tmp = record.with_extension("txt.tmp");
    std::fs::write(&tmp, file)
        .and_then(|()| std::fs::rename(&tmp, record))
        .map_err(|err| CoorError::Io(format!("cannot write {}: {err}", record.display())))
}

/// Forget the watch path. A missing record is not an error.
pub fn forget(record: &Path) -> Result<(), CoorError> {
    match std::fs::remove_file(record) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(CoorError::Io(format!(
            "cannot remove {}: {err}",
            record.display()
        ))),
        _ => Ok(()),
    }
}

/// The kept watch path, or `None` for a missing, empty or bad record.
pub fn load(record: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(record).ok()?;
    let line = text.lines().next()?.trim();
    (!line.is_empty() && !line.chars().any(char::is_control)).then(|| PathBuf::from(line))
}

/// True when the record exists (a session runs), false when it is missing. A different read error is
/// its kind, with no path: the caller must not read it as "no session" (#528).
pub fn exists(record: &Path) -> Result<bool, std::io::ErrorKind> {
    match std::fs::read(record) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err.kind()),
    }
}

/// The size and the mtime of the watched file. `None` when it is missing or not a file.
pub fn read(path: &Path) -> Option<(u64, Option<SystemTime>)> {
    let meta = std::fs::metadata(path).ok()?;
    meta.is_file().then(|| (meta.len(), meta.modified().ok()))
}

/// The progress of one watched file between two readings. The first reading takes the mtime as the last
/// progress; a later reading with a different size is a progress (growth, or a rotation to a new file).
#[derive(Debug, Default)]
pub struct Tracker {
    path: Option<PathBuf>,
    size: Option<u64>,
    progress: Option<SystemTime>,
}

impl Tracker {
    /// Take one reading and give the age of the last progress by the clock of this host.
    pub fn observe(
        &mut self,
        path: &Path,
        size: u64,
        mtime: Option<SystemTime>,
        now: SystemTime,
    ) -> Duration {
        // A different path starts again: its history is not the history of the old file.
        if self.path.as_deref() != Some(path) {
            *self = Tracker {
                path: Some(path.to_owned()),
                ..Tracker::default()
            };
        }
        // A time in the future (a bad clock or mtime) never reads as progress from the future.
        let seen = mtime.map_or(now, |time| time.min(now));
        match (self.size, self.progress) {
            (Some(old), Some(last)) if old == size => self.progress = Some(last),
            (Some(_), Some(last)) => self.progress = Some(seen.max(last)),
            _ => self.progress = Some(seen),
        }
        self.size = Some(size);
        now.duration_since(self.progress.unwrap_or(now))
            .unwrap_or(Duration::ZERO)
    }
}

/// The watch state of one `coor monitor`.
#[derive(Debug, Default)]
pub struct MonitorWatch {
    tracker: Tracker,
    /// Issue #420: the progress of the logs of the registered jobs.
    jobs: crate::job_stall::JobWatch,
}

impl MonitorWatch {
    /// The body of one progress report, or `None` without a watch record or a readable file.
    pub fn report(&mut self, record: &Path, now: SystemTime) -> Option<Value> {
        let path = load(record)?;
        let (size, mtime) = read(&path)?;
        let age = self.tracker.observe(&path, size, mtime, now);
        Some(json!({"op": "progress", "age_s": age.as_secs().min(86_400)}))
    }

    /// One progress report at a heartbeat. A failure is a note, never an error. The note has no path.
    pub fn beat(&mut self, client: &Client, settings: &Settings) -> Option<String> {
        let agent = settings.agent_id.as_deref()?;
        let record = record_path(&settings.home, &settings.channel, agent);
        let now = SystemTime::now();
        let session = self.report(&record, now).and_then(|body| {
            client
                .post_json("status", &body)
                .err()
                .map(|err| format!("could not send the session progress: {err}"))
        });
        let jobs = self.jobs.beat(client, settings, now);
        match (session, jobs) {
            (Some(a), Some(b)) => Some(format!("{a}; {b}")),
            (a, b) => a.or(b),
        }
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
