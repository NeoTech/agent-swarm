//! `coor agent soak` (NeoTech/agent-swarm#328, "Done means"): check from loop.log and runs/sessions.tsv that each named agent ran a time window with no manual step; the record formats are those of record.rs and run.rs (#330).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

use crate::error::CoorError;

use super::layout::{self, Layout};
use super::soak_args::SoakArgs;
use super::soak_need::summary;
pub use super::soak_report::report;
use super::soak_report::{span, time};

/// The loop log of the agent folder (`record::LOG_FILE`; record.rs is Unix only).
pub const LOG_FILE: &str = "loop.log";
/// The loop log before its last move (`record::Log::line` at 5 MB).
pub const OLD_LOG_FILE: &str = "loop.log.1";
/// The session table in `runs/` (`record::SESSIONS_FILE`).
pub const SESSIONS_FILE: &str = "sessions.tsv";

/// What one line of loop.log tells about the loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// `start: agent ...`: the loop started.
    Start,
    /// `end: SIGTERM|SIGHUP|SIGINT` or a plain `end` (`--rounds`): a stop
    /// from outside the loop.
    Stop(String),
    /// `end: exit <code>: <error>` ([`error_end`]): the loop failed. The
    /// code is `None` in the line of an older coor (`end: <error>`).
    Failed(Option<u8>, String),
    /// `self-stop: <why>`: the loop wrote STOP; a person must remove it.
    SelfStop(String),
    /// `pause: <why>`: the STOP file or a HOLD or FREEZE.
    Pause(String),
    /// `pause ended: ...`.
    PauseEnded,
    Other,
}

/// One line of loop.log with its time (Unix seconds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub at: i64,
    pub kind: Kind,
}

/// One line of runs/sessions.tsv.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub at: i64,
    pub tool: String,
    /// The model of the session; `-` is the default of the tool (#468).
    pub model: String,
    pub done: bool,
}

/// The lines of loop.log that start with an RFC 3339 time. Other lines
/// (a cut line, a hand edit) are skipped.
pub fn parse_log(text: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = text
        .lines()
        .filter_map(|line| {
            let (time, rest) = line.split_once(' ')?;
            let at = time.parse::<jiff::Timestamp>().ok()?.as_second();
            Some(Line {
                at,
                kind: kind(rest),
            })
        })
        .collect();
    // loop.log.1 and loop.log are read in this order; keep the order of equal times.
    lines.sort_by_key(|line| line.at);
    lines
}

/// The loop writes a loop.log record at least this often (`Log::beat_at` in
/// the monitor pump, also during a wait and a session).
pub const BEAT_S: i64 = 600;
/// A longer time in the window with no loop.log record is a FAIL: the loop
/// was not running (a crash with no restart, a stop with no end line).
/// Three beats, so that one late beat does not fail the check.
pub const MAX_SILENCE_S: i64 = 3 * BEAT_S;

/// The exit code that the systemd unit does not restart
/// (`RestartPreventExitStatus=2` in service_unit.rs): a usage or config error.
pub const NO_RESTART_EXIT: u8 = 2;

/// The loop.log line of a loop that ends with an error. It has the exit code,
/// so that `soak` knows if the service starts the loop again.
pub fn error_end(err: &CoorError) -> String {
    format!("end: exit {}: {err}", err.exit_code())
}

fn kind(text: &str) -> Kind {
    if text == "end" {
        return Kind::Stop("end (--rounds or no service)".into());
    }
    if let Some(why) = text.strip_prefix("end: ") {
        if let "SIGTERM" | "SIGHUP" | "SIGINT" = why {
            return Kind::Stop(why.into());
        }
        let coded = why
            .strip_prefix("exit ")
            .and_then(|rest| rest.split_once(": "))
            .and_then(|(code, rest)| Some((code.parse::<u8>().ok()?, rest)));
        return match coded {
            Some((code, rest)) => Kind::Failed(Some(code), rest.into()),
            None => Kind::Failed(None, why.into()),
        };
    }
    if text.starts_with("start: ") {
        return Kind::Start;
    }
    if let Some(why) = text.strip_prefix("self-stop: ") {
        return Kind::SelfStop(why.into());
    }
    if let Some(why) = text.strip_prefix("pause: ") {
        return Kind::Pause(why.into());
    }
    if text.starts_with("pause ended") {
        return Kind::PauseEnded;
    }
    Kind::Other
}

/// The lines of runs/sessions.tsv: stamp, tool, model, exit, seconds, result.
pub fn parse_sessions(text: &str) -> Vec<Session> {
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let at = jiff::civil::DateTime::strptime("%Y%m%dT%H%M%SZ", fields.first()?)
                .ok()?
                .to_zoned(jiff::tz::TimeZone::UTC)
                .ok()?
                .timestamp()
                .as_second();
            Some(Session {
                at,
                tool: fields.get(1).unwrap_or(&"").to_string(),
                model: fields
                    .get(2)
                    .filter(|m| !m.is_empty())
                    .unwrap_or(&"-")
                    .to_string(),
                done: fields
                    .get(5)
                    .is_some_and(|r| r.trim_start().starts_with("RESULT: DONE")),
            })
        })
        .collect()
}

/// The result of the check of one window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Soak {
    pub from: i64,
    pub to: i64,
    pub first: Option<i64>,
    pub last: Option<i64>,
    /// Loop starts in the window.
    pub starts: usize,
    /// Starts after an error end or a crash with no end line: the service did them.
    pub restarts: usize,
    pub sessions: usize,
    pub done: usize,
    pub tools: BTreeSet<String>,
    /// The number of sessions of each model in the window (#468).
    pub models: BTreeMap<String, usize>,
    /// The longest time in the window with no loop.log record, in seconds.
    pub silence: i64,
    /// The start of that time.
    pub silence_from: i64,
    /// Each reason for FAIL. Empty: PASS.
    pub problems: Vec<String>,
}

impl Soak {
    /// Keep the time `before..at` if it is the longest silence.
    fn quiet(&mut self, before: i64, at: i64) {
        if at - before > self.silence {
            self.silence = at - before;
            self.silence_from = before;
        }
    }
}

/// The state of the loop after some lines.
#[derive(Default)]
struct State {
    running: bool,
    paused: bool,
}

impl State {
    fn take(&mut self, kind: &Kind) {
        match kind {
            Kind::Start => {
                self.running = true;
                self.paused = false;
            }
            Kind::Stop(_) | Kind::Failed(..) => self.running = false,
            Kind::SelfStop(_) | Kind::Pause(_) => self.paused = true,
            Kind::PauseEnded => self.paused = false,
            Kind::Other => {}
        }
    }
}

/// Check the window `from..=to` (Unix seconds).
pub fn judge(lines: &[Line], sessions: &[Session], stop_file: bool, from: i64, to: i64) -> Soak {
    let mut soak = Soak {
        from,
        to,
        first: lines.first().map(|l| l.at),
        last: lines.iter().rev().find(|l| l.at <= to).map(|l| l.at),
        ..Soak::default()
    };
    let mut state = State::default();
    for line in lines.iter().filter(|l| l.at < from) {
        state.take(&line.kind);
    }
    match soak.first {
        None => soak.problems.push("loop.log has no record".into()),
        Some(first) if first > from => soak.problems.push(format!(
            "the first record of loop.log is at {}, after the start of the window",
            time(first)
        )),
        Some(_) if !state.running => soak
            .problems
            .push("the loop was not running at the start of the window".into()),
        Some(_) if state.paused => soak
            .problems
            .push("the loop was paused at the start of the window".into()),
        Some(_) => {}
    }
    let mut failed: Option<(i64, String)> = None;
    let mut before = from;
    soak.silence_from = from;
    for line in lines.iter().filter(|l| (from..=to).contains(&l.at)) {
        soak.quiet(before, line.at);
        before = line.at;
        let at = time(line.at);
        match &line.kind {
            Kind::Start => {
                soak.starts += 1;
                if failed.take().is_some() || state.running {
                    soak.restarts += 1;
                }
            }
            Kind::Stop(why) => soak.problems.push(format!(
                "{at} the loop ended ({why}): a person, a reboot or a new service install stopped it"
            )),
            // systemd does not restart exit 2, so the next start can be a
            // person. An older coor wrote no code: fail closed.
            Kind::Failed(Some(NO_RESTART_EXIT), why) => soak.problems.push(format!(
                "{at} the loop ended with exit {NO_RESTART_EXIT} ({why}): systemd does not restart it, so a later start can be a manual step"
            )),
            Kind::Failed(None, why) => soak.problems.push(format!(
                "{at} the loop ended with an error and no exit code (an older coor) ({why}): a later start can be a manual step"
            )),
            Kind::Failed(Some(_), why) => failed = Some((line.at, why.clone())),
            Kind::SelfStop(why) => soak.problems.push(format!("{at} self-stop: {why}")),
            Kind::Pause(why) => soak.problems.push(format!("{at} pause: {why}")),
            Kind::PauseEnded | Kind::Other => {}
        }
        state.take(&line.kind);
    }
    soak.quiet(before, to);
    if soak.first.is_some() && soak.silence > MAX_SILENCE_S {
        soak.problems.push(format!(
            "{} no loop.log record for {} (the loop writes one at least each {} min): the loop was not running",
            time(soak.silence_from),
            span(soak.silence),
            BEAT_S / 60
        ));
    }
    if let Some((at, why)) = failed {
        soak.problems.push(format!(
            "{} the loop ended with an error and did not start again: {why}",
            time(at)
        ));
    }
    if stop_file {
        soak.problems
            .push("the STOP file of the agent folder exists now".into());
    }
    for session in sessions.iter().filter(|s| (from..=to).contains(&s.at)) {
        soak.sessions += 1;
        soak.done += usize::from(session.done);
        // A line with no tool counts as the tool `-`, so that it cannot
        // hide from the one-tool rule of `--need-tool` (soak_need.rs).
        soak.tools.insert(if session.tool.is_empty() {
            "-".to_string()
        } else {
            session.tool.clone()
        });
        *soak.models.entry(session.model.clone()).or_default() += 1;
    }
    if soak.sessions == 0 {
        soak.problems
            .push("no session started in the window".into());
    }
    soak
}

/// A file that may be missing (empty text). Bad UTF-8 is replaced.
fn read_optional(path: &Path) -> Result<String, CoorError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        // A folder error (exit 2), so that a script can tell it from a FAIL (exit 1).
        Err(err) => Err(CoorError::Config(format!(
            "cannot read {}: {err}",
            path.display()
        ))),
    }
}

/// Check the agent folder `name` for the window `from..=now`.
fn check_folder(agents: &Path, name: &str, from: i64, now: i64) -> Result<Soak, CoorError> {
    let layout = Layout::new(agents, name)?;
    if !layout.env_file().is_file() {
        return Err(CoorError::Config(format!(
            "{} does not exist: run coor agent init {name} first",
            layout.env_file().display(),
        )));
    }
    let mut log = read_optional(&layout.root.join(OLD_LOG_FILE))?;
    log.push('\n');
    log.push_str(&read_optional(&layout.root.join(LOG_FILE))?);
    let sessions = read_optional(&layout.runs().join(SESSIONS_FILE))?;
    Ok(judge(
        &parse_log(&log),
        &parse_sessions(&sessions),
        layout.stop_file().exists(),
        from,
        now,
    ))
}

/// Run `coor agent soak` with the window that ends at `now` (Unix seconds).
/// The answer is the exit code: 0 PASS, 1 FAIL. Each agent gets its report.
/// With more than one agent or with `--need-tool`, the summary of
/// soak_need.rs comes last and gives the code.
pub fn run_at(
    args: &SoakArgs,
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    now: i64,
) -> Result<u8, CoorError> {
    let agents = layout::agents_dir(args.agents_dir.as_deref(), env)?;
    let hours =
        i64::try_from(args.hours).map_err(|_| CoorError::Usage("--hours is too large".into()))?;
    // Check each folder before the first report: a missing folder is a
    // usage error (exit 2), not a FAIL after half a report.
    let mut results = Vec::with_capacity(args.names.len());
    for name in &args.names {
        results.push((
            name.clone(),
            check_folder(&agents, name, now - hours * 3600, now)?,
        ));
    }
    let mut text = String::new();
    for (name, soak) in &results {
        text.push_str(&report(name, args.hours, soak));
    }
    let pass = if results.len() > 1 || !args.need_tools.is_empty() {
        let (summary, pass) = summary(&results, &args.need_tools, args.hours);
        text.push_str(&summary);
        pass
    } else {
        results.iter().all(|(_, soak)| soak.problems.is_empty())
    };
    out.write_all(text.as_bytes())
        .map_err(|err| CoorError::Io(format!("cannot write the report: {err}")))?;
    Ok(if pass { 0 } else { 1 })
}

/// Run `coor agent soak` for the window that ends now.
pub fn run(
    args: &SoakArgs,
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> Result<u8, CoorError> {
    run_at(args, env, out, jiff::Timestamp::now().as_second())
}

#[cfg(test)]
#[path = "soak_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "soak_cmd_tests.rs"]
mod cmd_tests;
