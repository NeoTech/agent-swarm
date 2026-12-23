//! One round of `coor agent run` (NeoTech/agent-swarm#330): the daily cap, `coor preflight` (docs/protocol.md section 25, exit codes 0, 10 and 20), the inbox of the session, one session, its record, and the release of the leases that it left.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::error::CoorError;
use crate::preflight::{self, Outcome};
use crate::preflight_first_run;
use crate::preflight_tool::Tool;
use crate::status;
use crate::tool_session::{self, Input};

use super::beat::{self, Beat};
use super::env_file as keys;
use super::extras::{self, Extras};
use super::listen::NEW_INBOX;
use super::prompt;
use super::record::{self, now, stamp};
use super::run::{hidden_vars, Loop};
use super::session::{self, Files};
use super::signals;

/// A session that ends faster than this with no RESULT line is a fast failure.
pub const FAST_SECONDS: i64 = 90;
/// After this number of fast failures in a row the loop writes STOP.
pub const FAST_MAX: u32 = 5;

#[path = "round_clock.rs"]
mod clock;
/// The longest run of `coor preflight`.
const PREFLIGHT_LIMIT: Duration = Duration::from_secs(120);

impl Loop<'_> {
    fn value(&self, key: &str) -> Option<String> {
        self.agent_env
            .get(key)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    }

    /// True when DAILY_MAX sessions started in this UTC day.
    pub fn daily_cap(&mut self) -> bool {
        let Some(max) = self.value(keys::DAILY_MAX) else {
            self.shown_cap = false;
            return false;
        };
        let Some(max) = max
            .parse::<usize>()
            .ok()
            .filter(|_| keys::valid_limit(&max))
        else {
            if !self.shown_cap {
                self.log.line(&format!(
                    "DAILY_MAX {max} is not a whole number above 0: no cap"
                ));
                self.shown_cap = true;
            }
            return false;
        };
        let count = record::sessions_on_day(&self.layout.runs(), now());
        if count < max {
            self.shown_cap = false;
            return false;
        }
        if !self.shown_cap {
            let until = record::rfc3339(record::next_day(now()));
            self.log.line(&format!(
                "daily cap: {count} of DAILY_MAX {max} sessions in this UTC day; no new session until {until}"
            ));
            self.set_status(json!({"state": "limited", "until": until, "text": format!("DAILY_MAX {max} sessions reached")}));
            self.shown_cap = true;
        }
        true
    }

    /// Run `coor preflight`. `Ok(level)` for READY; `Err(seconds)` to wait.
    pub fn preflight(&mut self) -> Result<String, u64> {
        if self.value(keys::PREFLIGHT).as_deref() == Some("off") {
            return Ok("full (PREFLIGHT=off)".into());
        }
        let retry_default = self.limit(keys::IDLE_SLEEP_S);
        let exe = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(err) => {
                self.log
                    .line(&format!("preflight: cannot find coor: {err}"));
                return Err(retry_default);
            }
        };
        let mut command = Command::new(exe);
        command
            .args(["preflight", "--tool", self.tool.name(), "--home"])
            .arg(self.layout.coor_home())
            // The first session of a new codex folder makes its first
            // session file (#579), as under `coor wrap` (#541).
            .arg(format!("--{}", preflight_first_run::OPTION))
            .stdin(Stdio::null());
        if let (Tool::Agy, Some(model)) = (self.tool, self.value(keys::MODEL)) {
            command.args(["--model", &model]);
        }
        for key in hidden_vars() {
            command.env_remove(key);
        }
        // The usage check reads the login of this agent, not the default one
        // (#377): the same variable and folder as the session, which runs in
        // the clone (#579).
        if let (Some(var), Some(dir)) = (
            self.tool.config_folder().0,
            self.value(keys::TOOL_CONFIG_DIR),
        ) {
            let clone = self.value(keys::CLONE).unwrap_or_default();
            command.env(
                var,
                tool_session::login_folder(std::path::Path::new(&clone), &dir),
            );
        }
        let out = self.layout.runs().join("preflight.out");
        let err_path = self.layout.runs().join("preflight.err");
        let files = (
            std::fs::File::create(&out),
            std::fs::File::create(&err_path),
        );
        let (stdout, stderr) = match files {
            (Ok(stdout), Ok(stderr)) => (stdout, stderr),
            (Err(err), _) | (_, Err(err)) => {
                self.log
                    .line(&format!("preflight: cannot open its output: {err}"));
                return Err(retry_default);
            }
        };
        // The session wait: its own process group, the loop events, SIGTERM.
        let deadline = Instant::now() + PREFLIGHT_LIMIT;
        let waited = session::wait_child(command, stdout, stderr, deadline, &mut || self.pump());
        let code = match waited {
            Ok((code, _, _)) => code,
            Err(err) => {
                self.log.line(&format!("preflight: cannot run: {err}"));
                return Err(retry_default);
            }
        };
        if signals::requested() {
            return Err(0);
        }
        let text = std::fs::read_to_string(&out).unwrap_or_default();
        let line = text.lines().last().unwrap_or("").to_string();
        let outcome = match (code, preflight::parse_line(&line)) {
            (Some(0 | 10 | 20), Some(outcome)) => outcome,
            (code, _) => {
                // The reason of the failure: the last line of its stderr,
                // short. `Log::line` removes a token.
                let err = std::fs::read_to_string(&err_path).unwrap_or_default();
                let why: String = err
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("no stderr")
                    .trim()
                    .chars()
                    .take(300)
                    .collect();
                self.log.line(&format!("preflight stderr: {why}"));
                Outcome::wait(&format!("preflight error (exit {code:?})"), None)
            }
        };
        match outcome {
            Outcome::Ready(level) => {
                if preflight_first_run::is_marked(&text) {
                    self.log.line(&format!(
                        "preflight: the usage of {} is not known yet: it has no session file",
                        self.tool.name()
                    ));
                }
                Ok(level.word().to_string())
            }
            Outcome::Wait { reason, retry } => {
                let wait = retry.unwrap_or(retry_default).clamp(10, 3600);
                self.log
                    .line(&format!("preflight WAIT {reason}: next try in {wait} s"));
                Err(wait)
            }
        }
    }

    /// Move the new inbox lines to `inbox.d/<stamp>.jsonl` for the session.
    fn take_inbox(&self, stamp: &str) -> String {
        let new = self.layout.inbox().join(NEW_INBOX);
        if !std::fs::metadata(&new).is_ok_and(|m| m.len() > 0) {
            return "none".into();
        }
        let kept = self.layout.inbox().join(format!("{stamp}.jsonl"));
        match std::fs::rename(&new, &kept) {
            Ok(()) => kept.display().to_string(),
            Err(err) => {
                self.log
                    .line(&format!("cannot move {}: {err}", new.display()));
                "none".into()
            }
        }
    }

    /// One session. The answer is the sleep before the next round, or
    /// `None` when a pause came before the session start: no session ran.
    pub fn round(&mut self, level: &str, extras: &Extras) -> Result<Option<Duration>, CoorError> {
        self.release_left("before the session");
        // Issue #517: a newer process version is named before the session, so the agent reads it before a lease.
        let process_note = match crate::process::round_notice(&self.client) {
            Ok(Some(note)) => {
                self.log.line(
                    "process version is newer: the prompt names the files to re-read before the next lease",
                );
                Some(note)
            }
            Ok(None) => None,
            Err(err) => {
                self.log
                    .line(&format!("cannot read the process version: {err}"));
                None
            }
        };
        let opened = now();
        let ts = stamp(opened);
        let body =
            json!({"state": "session", "text": format!("session {ts} ({})", self.tool.name())});
        self.set_status(body.clone());
        // #561: the read of the prompt file of the clone can block. It comes before the pause check.
        let clone = std::path::PathBuf::from(self.value(keys::CLONE).unwrap_or_default());
        let (template, source) = prompt::template(&clone);
        // #537, #561: the broker requests and the prompt read above can take
        // seconds. A pause that came in that time starts no session: a hold
        // waits in the monitor until the loop takes it, and the check comes
        // before the inbox moves, so the inbox stays new.
        self.settle();
        if self.session_start_stopped() {
            return Ok(None);
        }
        self.released_unshown = 0;
        let inbox = self.take_inbox(&ts);
        let coor_home = self.layout.coor_home().display().to_string();
        let host = self.value(keys::HOST_LABEL).unwrap_or_default();
        let text = prompt::fill(
            &template,
            &prompt::Values {
                agent: &self.me,
                tool: self.tool.name(),
                level,
                inbox: &inbox,
                coor_home: &coor_home,
                host_label: &host,
            },
        );
        let text = match &extras.focus {
            Some(focus) => extras::add_focus(&text, focus),
            None => text,
        };
        let text = match &process_note {
            Some(note) => extras::add_process(&text, note),
            None => text,
        };
        let runs = self.layout.runs();
        let files = Files {
            result: runs.join(format!("{ts}.result.md")),
            log: runs.join(format!("{ts}.log")),
        };
        let model = self.value(keys::MODEL);
        let config_dir = self.value(keys::TOOL_CONFIG_DIR).unwrap_or_default();
        let timeout = self.limit(keys::SESSION_TIMEOUT_S);
        let root = self.layout.root.clone();
        let mut plan = tool_session::plan(&Input {
            tool: self.tool,
            prompt: &text,
            clone: &clone,
            root: &root,
            result: &files.result,
            config_dir: &config_dir,
            model: model.as_deref(),
            allow_claude_gpt: self.value(keys::AGY_ALLOW_CLAUDE_GPT).as_deref() == Some("1"),
            timeout_s: timeout,
            env: self.env,
        })?;
        // TOOL_ENV_FILE goes to the tool only, after the variables of coor (#468).
        plan.set_env.extend(extras.tool_env.iter().cloned());
        for note in &plan.notes {
            self.log.line(note);
        }
        let model = plan.model.clone();
        self.log.line(&format!(
            "session start {ts}: {} model {} level {level}, inbox {inbox}, prompt from {source}{}",
            self.tool.name(),
            model.as_deref().unwrap_or("(tool default)"),
            extras.describe()
        ));
        let every = beat::interval(self.value(keys::SESSION_BEAT_S).as_deref());
        self.session_beat = Some(Beat::new(body, Instant::now(), every));
        let hide = hidden_vars();
        let pause = Duration::from_secs(self.limit(keys::SLEEP_S).min(60));
        let run = session::Run {
            plan: &plan,
            clone: &clone,
            files: &files,
            deadline: Instant::now() + Duration::from_secs(timeout),
            resume_pause: pause,
            hide: &hide,
            coor_home: &self.layout.coor_home(),
        };
        // #576: the fast-failure clock starts when the tool starts.
        let tool_start = Instant::now();
        let ended = session::run(&run, &mut || {
            self.pump();
            self.beat_session();
        });
        self.session_beat = None;
        let ended = ended?;
        let seconds = clock::session_seconds(tool_start, Instant::now());
        let result = ended.result.clone().map(|r| clean(&r));
        let code = match (ended.code, ended.timed_out, ended.stopped) {
            (_, true, _) => "timeout".to_string(),
            (_, _, true) => "stopped".to_string(),
            (Some(code), _, _) => code.to_string(),
            (None, _, _) => "signal".to_string(),
        };
        let shown = result.clone().unwrap_or_else(|| "no RESULT line".into());
        let model_text = model.unwrap_or_else(|| "-".into());
        record::add_session(
            &runs,
            [
                &ts,
                self.tool.name(),
                &model_text,
                &code,
                &seconds.to_string(),
                result.as_deref().unwrap_or(""),
            ],
        )?;
        self.log.line(&format!(
            "session end {ts}: exit {code}, {seconds} s, {} resumes, {shown}",
            ended.resumes
        ));
        let released = self.release_left("after the session");
        // #528: a hold that came during the session pauses next; its status names these leases.
        if self.shown_pause.is_none() && self.pause_reason().is_some() {
            self.released_unshown += released;
        }
        if ended.stopped {
            return Ok(Some(Duration::ZERO));
        }
        if clock::fast_session(seconds, result.is_some(), ended.timed_out) {
            let detail = format!("see {}", files.log.display());
            if self.fast_failure(&detail) {
                return Ok(Some(Duration::ZERO));
            }
        } else {
            self.fast_failures = 0;
        }
        let busy = result
            .as_deref()
            .is_some_and(|r| r.starts_with("RESULT: DONE"));
        let sleep = self.limit(if busy {
            keys::SLEEP_S
        } else {
            keys::IDLE_SLEEP_S
        });
        let mut body = json!({"state": "sleeping", "until": record::rfc3339(now() + sleep as i64)});
        if let Some(r) = &result {
            body["last_result"] = json!(r);
        }
        self.set_status(body);
        Ok(Some(Duration::from_secs(sleep)))
    }
}

impl Loop<'_> {
    /// Count one fast failure (a session or a round that failed at once).
    /// True when it was the last one allowed: STOP is written.
    pub fn fast_failure(&mut self, detail: &str) -> bool {
        self.fast_failures += 1;
        self.log.line(&format!(
            "fast failure {} of {FAST_MAX}: {detail}",
            self.fast_failures
        ));
        if self.fast_failures < FAST_MAX {
            return false;
        }
        self.fast_failures = 0;
        let why = format!(
            "{FAST_MAX} sessions in a row ended in less than {FAST_SECONDS} s with no RESULT line or failed to start (last: {detail})"
        );
        self.self_stop(&why);
        let text = status::one_line("text", &why).unwrap_or_else(|_| "fast failures".into());
        self.set_status(json!({"state": "stopped", "text": text}));
        true
    }
}

/// One line for the log and the status: no control character, no token.
fn clean(text: &str) -> String {
    let line =
        status::one_line("last_result", text).unwrap_or_else(|_| "RESULT: (not shown)".into());
    if crate::message::contains_token(&line) {
        "RESULT: (the line held a token; it is not shown)".into()
    } else {
        line
    }
}
