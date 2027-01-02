//! The work check of `coor agent run` (NeoTech/agent-swarm#696): after the preflight and before a model session, a command of the owner or the built-in check (messages, own PRs, `coor next --dry-run`, `coor digest --help-wanted`) says if there is work; a check that is not sure starts the session.

use std::fs::File;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::issue_source::ENV_GH;
use crate::{error, settings};

use super::env_file::{self as keys, AgentEnv};
use super::listen::NEW_INBOX;
use super::record::{self, now, rfc3339};
use super::run::{hidden_vars, Loop};
use super::work_check_prs as prs;
use super::{session, signals};

/// The count of the saved sessions, in the agent folder.
pub const STATE_FILE: &str = "work-check.json";
/// The value of `WORK_CHECK` for the built-in check.
pub const BUILTIN: &str = "builtin";
/// The exit code of a command that found no work (WAIT of `coor preflight`).
const EXIT_NONE: i32 = 20;
/// The default of `WORK_CHECK_MAX_H`.
const DEFAULT_MAX_H: i64 = 6;
/// The longest run of one program of the check.
const LIMIT: Duration = Duration::from_secs(120);

/// The setting `WORK_CHECK`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Check {
    Off,
    Builtin,
    /// A program and its arguments. No shell reads them.
    Command(Vec<String>),
}

impl Check {
    fn of(env: &AgentEnv) -> Check {
        let words: Vec<String> = env
            .get(keys::WORK_CHECK)
            .unwrap_or("")
            .split_whitespace()
            .map(str::to_string)
            .collect();
        match words.first().map(String::as_str) {
            None => Check::Off,
            Some("off") if words.len() == 1 => Check::Off,
            Some(BUILTIN) if words.len() == 1 => Check::Builtin,
            Some(_) => Check::Command(words),
        }
    }
}

/// The hours of `WORK_CHECK_MAX_H`. `Err`: the bad value; the default counts.
fn max_hours(env: &AgentEnv) -> Result<i64, String> {
    match env.get(keys::WORK_CHECK_MAX_H).filter(|v| !v.is_empty()) {
        None => Ok(DEFAULT_MAX_H),
        Some(value) => value
            .parse()
            .ok()
            .filter(|_| keys::valid_limit(value))
            .ok_or_else(|| {
                format!(
                    "WORK_CHECK_MAX_H {value} is not a whole number above 0: {DEFAULT_MAX_H} counts"
                )
            }),
    }
}

/// The `setting:` line of `coor agent init`. The flag is true for a problem.
pub fn report(env: &AgentEnv) -> (String, bool) {
    let hours = match max_hours(env) {
        Ok(hours) => hours,
        Err(why) => return (why, true),
    };
    let what = match Check::of(env) {
        Check::Off => {
            return (
                "WORK_CHECK not set: each round starts a session".into(),
                false,
            )
        }
        Check::Builtin => "the built-in check".to_string(),
        Check::Command(words) => format!("the command {}", words.join(" ")),
    };
    let text = format!(
        "WORK_CHECK: {what} runs before each session; a session starts at least every {hours} h"
    );
    (text, false)
}

/// What the check found.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Found {
    Work(String),
    Nothing,
    /// The session starts, as with no check.
    Unsure(String),
}

/// The last line of `runs/sessions.tsv`: the start and the result.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Last {
    at: i64,
    result: String,
}

fn last_session(table: &str) -> Option<Last> {
    let fields: Vec<&str> = table.lines().last()?.split('\t').collect();
    let at = jiff::civil::DateTime::strptime("%Y%m%dT%H%M%SZ", fields.first()?)
        .ok()?
        .to_zoned(jiff::tz::TimeZone::UTC)
        .ok()?
        .timestamp()
        .as_second();
    let result = fields.get(5).unwrap_or(&"").trim().to_string();
    Some(Last { at, result })
}

/// The sessions that the check saved. The file keeps them over a restart.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Saved {
    /// The first check in a row that found no work (Unix seconds).
    since: Option<i64>,
    /// The sessions saved since then.
    row: u64,
    total: u64,
}

impl Saved {
    /// A missing or bad file starts the count again: it decides nothing.
    fn read(path: &Path) -> Saved {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let value: Value = serde_json::from_str(&text).unwrap_or_default();
        let count = |key: &str| value.get(key).and_then(Value::as_u64).unwrap_or(0);
        Saved {
            since: value.get("since").and_then(Value::as_i64),
            row: count("row"),
            total: count("total"),
        }
    }

    fn write(&self, path: &Path) -> std::io::Result<()> {
        let value = json!({"since": self.since, "row": self.row, "total": self.total});
        std::fs::write(path, format!("{value}\n"))
    }

    fn add(&mut self, at: i64) {
        self.since.get_or_insert(at);
        self.row = self.row.saturating_add(1);
        self.total = self.total.saturating_add(1);
    }

    fn text(&self) -> String {
        let since = rfc3339(self.since.unwrap_or_default());
        format!(
            "no work since {since}: sessions saved {}, in total {}",
            self.row, self.total
        )
    }
}

/// The first PR of the JSON answer of `coor digest --help-wanted`.
fn first_candidate(json: &str) -> Result<Option<u64>, String> {
    let bad = || "the help-wanted list is not valid".to_string();
    let value: Value = serde_json::from_str(json).map_err(|_| bad())?;
    let list = value.get("candidates").and_then(Value::as_array);
    match list.ok_or_else(bad)?.first() {
        None => Ok(None),
        Some(first) => first
            .get("pr")
            .and_then(Value::as_u64)
            .map(Some)
            .ok_or_else(bad),
    }
}

impl Loop<'_> {
    /// Look for work before a session. True when there is none: this call
    /// waited, and the caller starts its pass again. False: start the session.
    pub(super) fn waited_for_work(&mut self) -> bool {
        let check = Check::of(&self.agent_env);
        if check == Check::Off {
            return false;
        }
        let found = self.look_for_work(&check);
        if signals::requested() {
            // The stop ended the check: the next pass ends the loop.
            return true;
        }
        let path = self.layout.root.join(STATE_FILE);
        let mut saved = Saved::read(&path);
        let why = match found {
            Found::Nothing => None,
            Found::Work(why) => Some(format!("work check: {why}")),
            Found::Unsure(why) => Some(format!("work check not sure, a session starts: {why}")),
        };
        if let Some(why) = why {
            self.log.line(&why);
            if saved.since.take().is_some() {
                saved.row = 0;
                self.keep_saved(&saved, &path);
            }
            return false;
        }
        saved.add(now());
        self.keep_saved(&saved, &path);
        let sleep = self.limit(keys::IDLE_SLEEP_S);
        let text = saved.text();
        self.log
            .line(&format!("work check: {text}; next check in {sleep} s"));
        let until = rfc3339(now() + sleep as i64);
        self.set_status(json!({"state": "sleeping", "until": until, "text": text}));
        self.wait_for_message(Duration::from_secs(sleep));
        true
    }

    fn keep_saved(&self, saved: &Saved, path: &Path) {
        if let Err(err) = saved.write(path) {
            self.log
                .line(&format!("cannot write {}: {err}", path.display()));
        }
    }

    /// Wait for `time`. A message to this agent, a stop or a new build of coor
    /// ends the wait; the main loop handles each of them.
    fn wait_for_message(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while !self.message_waits() && !signals::requested() {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || self.idle(left.min(Duration::from_secs(1))) {
                return;
            }
        }
    }

    /// True when the next session has a message to read.
    fn message_waits(&self) -> bool {
        let new = self.layout.inbox().join(NEW_INBOX);
        std::fs::metadata(new).is_ok_and(|meta| meta.len() > 0)
    }

    fn look_for_work(&mut self, check: &Check) -> Found {
        if self.message_waits() {
            return Found::Work("a message waits".into());
        }
        let table = std::fs::read_to_string(self.layout.runs().join(record::SESSIONS_FILE));
        let Some(last) = last_session(&table.unwrap_or_default()) else {
            return Found::Unsure("no earlier session is on record".into());
        };
        let hours = max_hours(&self.agent_env).unwrap_or_else(|why| {
            self.log.line_once(&why);
            DEFAULT_MAX_H
        });
        // An age below 0 is a clock that went back: not sure, so a session.
        if !(0..hours.saturating_mul(3600)).contains(&(now() - last.at)) {
            return Found::Work(format!("no session started in the last {hours} h"));
        }
        let found = match check {
            Check::Off => Err("no check is set".into()),
            Check::Builtin => self.builtin_check(&last),
            Check::Command(words) => self.owner_check(words),
        };
        found.unwrap_or_else(Found::Unsure)
    }

    /// The command of the owner: exit 0 is work, 20 is none.
    fn owner_check(&mut self, words: &[String]) -> Result<Found, String> {
        let (program, args) = words.split_first().ok_or("the command is empty")?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        match self.ask(Path::new(program), &args)? {
            (0, _) => Ok(Found::Work("the command found work".into())),
            (EXIT_NONE, _) => Ok(Found::Nothing),
            (code, _) => Err(self.failure("the command", code)),
        }
    }

    /// Own PRs, then a free issue, then a review or an audit. The first one
    /// that is there ends the check.
    fn builtin_check(&mut self, last: &Last) -> Result<Found, String> {
        // A session with a different end can have left work that no list shows,
        // for example a claimed issue with no PR.
        if !last.result.starts_with("RESULT: IDLE") {
            return Err("the last session did not end with RESULT: IDLE".into());
        }
        let repo = self.agent_env.get(keys::REPO).unwrap_or("").to_string();
        if repo.is_empty() {
            return Err("REPO of agent.env is not set".into());
        }
        let exe = self.update.exe.clone();
        let exe = exe.ok_or("cannot find this executable")?;
        let gh = (self.env)(ENV_GH)
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| "gh".into());
        let limit = prs::LIMIT.to_string();
        let list = [
            "pr",
            "list",
            "--repo",
            &repo,
            "--state",
            "open",
            "--author",
            "@me",
            "--limit",
            &limit,
            "--json",
            prs::FIELDS,
        ];
        let own = match self.ask(Path::new(&gh), &list)? {
            (0, text) => prs::waiting(&text, &self.me, last.at)?,
            (code, _) => return Err(self.failure("the list of the own PRs", code)),
        };
        if let Some(why) = own {
            return Ok(Found::Work(why));
        }
        match self.ask(&exe, &["next", "--dry-run"])? {
            (0, _) => return Ok(Found::Work("an issue is free".into())),
            (code, _) if code == i32::from(error::EXIT_NO_WORK) => {}
            (code, _) => return Err(self.failure("coor next --dry-run", code)),
        }
        let me = self.me.clone();
        let wanted = [
            "digest",
            "--help-wanted",
            "--kind",
            "review,audit",
            "--repo",
            &repo,
            "--agent",
            &me,
            "--json",
        ];
        match self.ask(&exe, &wanted)? {
            (0, text) => Ok(match first_candidate(&text)? {
                Some(pr) => Found::Work(format!("PR #{pr} waits for a review or an audit")),
                None => Found::Nothing,
            }),
            (code, _) => Err(self.failure("coor digest --help-wanted", code)),
        }
    }

    /// Run one program of the check in the clone, with the settings folder of
    /// this agent. The answer is its exit code and its stdout.
    fn ask(&mut self, program: &Path, args: &[&str]) -> Result<(i32, String), String> {
        let mut command = Command::new(program);
        command
            .args(args)
            .current_dir(self.agent_env.get(keys::CLONE).unwrap_or("."))
            .stdin(Stdio::null());
        for key in hidden_vars() {
            command.env_remove(key);
        }
        command.env(settings::ENV_HOME, self.layout.coor_home());
        let out = self.layout.runs().join("work-check.out");
        let open = |path: &Path| {
            File::create(path).map_err(|err| format!("cannot open {}: {err}", path.display()))
        };
        let (stdout, stderr) = (open(&out)?, open(&self.error_file())?);
        let end = Instant::now() + LIMIT;
        let name = program.display();
        match session::wait_child(command, stdout, stderr, end, &mut || self.pump()) {
            Ok((Some(code), _, _)) => std::fs::read_to_string(&out)
                .map(|text| (code, text))
                .map_err(|err| format!("cannot read the answer of {name}: {err}")),
            Ok((None, true, _)) => Err(format!("{name}: no answer in {} s", LIMIT.as_secs())),
            Ok((None, false, _)) => Err(format!("{name}: a signal ended it")),
            Err(err) => Err(format!("{name}: {err}")),
        }
    }

    fn error_file(&self) -> std::path::PathBuf {
        self.layout.runs().join("work-check.err")
    }

    /// The text of a failed program, with the last line of its stderr.
    /// `Log::line` removes a token.
    fn failure(&self, what: &str, code: i32) -> String {
        let err = std::fs::read_to_string(self.error_file()).unwrap_or_default();
        let last = err.lines().rev().find(|line| !line.trim().is_empty());
        let last: String = last
            .unwrap_or("no stderr")
            .trim()
            .chars()
            .take(300)
            .collect();
        format!("{what} gave exit {code}: {last}")
    }
}

#[cfg(test)]
#[path = "work_check_tests.rs"]
mod tests;
