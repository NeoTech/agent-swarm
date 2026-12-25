//! The records of `coor agent run` (NeoTech/agent-swarm#330): `loop.log` with UTC times (RFC 3339), one `runs/sessions.tsv` line for each session, and the count of sessions of one UTC day for DAILY_MAX.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::credentials::Token;
use crate::error::CoorError;

/// The name of the loop log in the agent folder.
pub const LOG_FILE: &str = "loop.log";
/// The session table in `runs/`.
pub const SESSIONS_FILE: &str = "sessions.tsv";
/// A log line that holds a token is replaced by this text.
const HIDDEN: &str = "(a line that held a token is not shown)";
/// The log is moved to `loop.log.1` at this size.
const MAX_LOG: u64 = 5 * 1024 * 1024;

/// Unix seconds now.
pub fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// `20261205T221500Z`: the name of the files of one session.
pub fn stamp(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds)
        .map(|t| t.strftime("%Y%m%dT%H%M%SZ").to_string())
        .unwrap_or_else(|_| seconds.to_string())
}

/// RFC 3339 text of a time, for the broker status.
pub fn rfc3339(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds)
        .map(|t| t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

/// The start of the next UTC day.
pub fn next_day(seconds: i64) -> i64 {
    (seconds.div_euclid(86_400) + 1) * 86_400
}

/// The loop log: each line goes to `loop.log` and to stderr.
pub struct Log {
    path: PathBuf,
    token: Token,
    /// The time of the last line (Unix seconds), for [`Log::beat_at`].
    last: Cell<i64>,
    /// The lines of [`Log::line_once`].
    once: RefCell<BTreeSet<String>>,
}

/// The heartbeat line of a loop that waits or runs a session (#328: `coor agent soak`).
pub const ALIVE: &str = "alive";

impl Log {
    pub fn new(root: &Path, token: Token) -> Log {
        Log {
            path: root.join(LOG_FILE),
            token,
            last: Cell::new(now()),
            once: RefCell::default(),
        }
    }

    /// Write a line that this loop did not write with this call before (#626).
    pub fn line_once(&self, text: &str) {
        if self.once.borrow_mut().insert(text.to_string()) {
            self.line(text);
        }
    }

    /// Write the [`ALIVE`] line when no line was written for `every`
    /// seconds before `at`. True when it wrote the line.
    pub fn beat_at(&self, at: i64, every: i64) -> bool {
        if at - self.last.get() < every {
            return false;
        }
        self.line(ALIVE);
        true
    }

    /// Write one line. A line with a token is never written. A failed write
    /// of the file still goes to stderr.
    pub fn line(&self, text: &str) {
        let flat: String = self
            .token
            .scrub(text)
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(600)
            .collect();
        let flat = if crate::message::contains_token(&flat) {
            HIDDEN.to_string()
        } else {
            flat
        };
        let at = now();
        self.last.set(at);
        let line = format!("{} {flat}\n", rfc3339(at));
        if std::fs::metadata(&self.path).is_ok_and(|m| m.len() > MAX_LOG) {
            let _ = std::fs::rename(&self.path, self.path.with_extension("log.1"));
        }
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .and_then(|mut file| file.write_all(line.as_bytes()));
        let mut err = crate::shown::stderr();
        let _ = write!(err, "coor agent: {line}");
        if let Err(why) = written {
            let _ = writeln!(
                err,
                "coor agent: cannot write {}: {why}",
                self.path.display()
            );
        }
    }
}

/// One line of `runs/sessions.tsv`: stamp, tool, model, exit, seconds, result.
pub fn add_session(runs: &Path, fields: [&str; 6]) -> Result<(), CoorError> {
    let path = runs.join(SESSIONS_FILE);
    let line: Vec<String> = fields
        .iter()
        .map(|f| f.replace(['\t', '\n', '\r'], " "))
        .collect();
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| writeln!(file, "{}", line.join("\t")))
        .map_err(|err| CoorError::Io(format!("cannot write {}: {err}", path.display())))
}

/// The number of sessions that started on the UTC day of `seconds`.
pub fn sessions_on_day(runs: &Path, seconds: i64) -> usize {
    let day: String = stamp(seconds).chars().take(8).collect();
    std::fs::read_to_string(runs.join(SESSIONS_FILE))
        .map(|text| text.lines().filter(|l| l.starts_with(&day)).count())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_days_and_the_daily_count_use_utc() {
        assert_eq!(stamp(0), "19700101T000000Z");
        assert_eq!(rfc3339(86_399), "1970-01-01T23:59:59Z");
        assert_eq!(next_day(86_399), 86_400);
        assert_eq!(next_day(86_400), 172_800);
        let dir = std::env::temp_dir().join(format!("coor-record-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(sessions_on_day(&dir, 0), 0);
        add_session(&dir, [&stamp(10), "grok", "-", "0", "5", "RESULT: DONE\tx"]).unwrap();
        add_session(&dir, [&stamp(20), "grok", "-", "0", "5", ""]).unwrap();
        add_session(&dir, [&stamp(86_400), "grok", "-", "0", "5", ""]).unwrap();
        assert_eq!(sessions_on_day(&dir, 86_399), 2);
        assert_eq!(sessions_on_day(&dir, 86_400), 1);
        let text = std::fs::read_to_string(dir.join(SESSIONS_FILE)).unwrap();
        assert!(text.lines().all(|l| l.split('\t').count() == 6), "{text}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_log_line_never_holds_the_token() {
        let dir = std::env::temp_dir().join(format!("coor-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let secret = "coor_live_0123456789abcdef0123456789abcdef";
        let log = Log::new(&dir, Token::new(secret).unwrap());
        log.line(&format!("the tool said {secret}"));
        log.line("plain line");
        let text = std::fs::read_to_string(dir.join(LOG_FILE)).unwrap();
        assert!(!text.contains(secret), "{text}");
        assert!(text.contains("plain line"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// #626: a record that stays open gives its line at the first stop only.
    #[test]
    fn a_line_once_is_written_one_time() {
        let dir = std::env::temp_dir().join(format!("coor-once-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = Log::new(&dir, Token::new("t0ken-of-a-test").unwrap());
        for line in ["left A open", "left A open", "left B open", "left A open"] {
            log.line_once(line);
        }
        let text = std::fs::read_to_string(dir.join(LOG_FILE)).unwrap();
        assert_eq!(text.matches("left A open").count(), 1, "{text}");
        assert_eq!(text.matches("left B open").count(), 1, "{text}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_quiet_log_gets_an_alive_line_after_the_interval() {
        // #328 review: soak needs a record during a long wait or session.
        let dir = std::env::temp_dir().join(format!("coor-beat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = Log::new(
            &dir,
            Token::new("coor_live_0123456789abcdef0123456789abcdef").unwrap(),
        );
        log.line("start: agent bot");
        let t = now();
        assert!(!log.beat_at(t + 599, 600), "too early");
        assert!(log.beat_at(t + 600, 600));
        // The alive line resets the interval (its time is the real clock).
        assert!(!log.beat_at(now() + 1, 600));
        let text = std::fs::read_to_string(dir.join(LOG_FILE)).unwrap();
        assert_eq!(
            text.lines().filter(|l| l.ends_with(" alive")).count(),
            1,
            "{text}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
