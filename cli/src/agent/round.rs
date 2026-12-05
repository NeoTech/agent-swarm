//! One round of `coor agent run` (NeoTech/agent-swarm#330): the daily cap, `coor preflight` (docs/protocol.md section 25, exit codes 0, 10 and 20), the inbox of the session, one session, its record, and the release of the leases that it left.

use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::error::CoorError;
use crate::lease_key::LeaseKey;
use crate::preflight::{self, Outcome};
use crate::preflight_checks::run_limited;
use crate::preflight_tool::Tool;
use crate::status;
use crate::tool_session::{self, Input};

use super::env_file as keys;
use super::listen::NEW_INBOX;
use super::prompt;
use super::record::{self, now, stamp};
use super::run::{hidden_vars, Loop};
use super::session::{self, Files};

/// A session that ends faster than this with no RESULT line is a fast failure.
pub const FAST_SECONDS: i64 = 90;
/// After this number of fast failures in a row the loop writes STOP.
pub const FAST_MAX: u32 = 5;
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
            .stderr(Stdio::null());
        if let (Tool::Agy, Some(model)) = (self.tool, self.value(keys::MODEL)) {
            command.args(["--model", &model]);
        }
        for key in hidden_vars() {
            command.env_remove(key);
        }
        command.process_group(0);
        let ran = match run_limited(&mut command, PREFLIGHT_LIMIT) {
            Ok(ran) => ran,
            Err(err) => {
                self.log.line(&format!("preflight: cannot run: {err}"));
                return Err(retry_default);
            }
        };
        let line = ran.stdout.lines().last().unwrap_or("").to_string();
        let outcome = match (
            ran.status.and_then(|s| s.code()),
            preflight::parse_line(&line),
        ) {
            (Some(0 | 10 | 20), Some(outcome)) => outcome,
            (code, _) => Outcome::wait(&format!("preflight error (exit {code:?})"), None),
        };
        match outcome {
            Outcome::Ready(level) => Ok(level.word().to_string()),
            Outcome::Wait { reason, retry } => {
                let wait = retry.unwrap_or(retry_default).clamp(10, 3600);
                self.log
                    .line(&format!("preflight WAIT {reason}: next try in {wait} s"));
                Err(wait)
            }
        }
    }

    /// Release each lease of this agent: no session runs now, so a lease
    /// that is left would get the monitor heartbeat for ever.
    pub fn release_left(&mut self, when: &str) {
        for key in self.my_leases() {
            let Ok(parsed) = LeaseKey::parse(&key) else {
                self.log
                    .line(&format!("lease {key:?} has a key that coor cannot release"));
                continue;
            };
            match self
                .client
                .delete_json(&format!("leases/{}", parsed.path_part()))
            {
                Ok(_) => self.log.line(&format!("released the lease {key} {when}")),
                Err(err) => self
                    .log
                    .line(&format!("cannot release the lease {key}: {err}")),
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

    /// One session. The answer is the sleep before the next round.
    pub fn round(&mut self, level: &str) -> Result<Duration, CoorError> {
        let start = now();
        let ts = stamp(start);
        self.release_left("before the session");
        let inbox = self.take_inbox(&ts);
        let clone = std::path::PathBuf::from(self.value(keys::CLONE).unwrap_or_default());
        let (template, source) = prompt::template(&clone);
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
        let runs = self.layout.runs();
        let files = Files {
            result: runs.join(format!("{ts}.result.md")),
            log: runs.join(format!("{ts}.log")),
        };
        let model = self.value(keys::MODEL);
        let config_dir = self.value(keys::TOOL_CONFIG_DIR).unwrap_or_default();
        let timeout = self.limit(keys::SESSION_TIMEOUT_S);
        let root = self.layout.root.clone();
        let plan = tool_session::plan(&Input {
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
        for note in &plan.notes {
            self.log.line(note);
        }
        self.log.line(&format!(
            "session start {ts}: {} level {level}, inbox {inbox}, prompt from {source}",
            self.tool.name()
        ));
        self.set_status(
            json!({"state": "session", "text": format!("session {ts} ({})", self.tool.name())}),
        );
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
        let ended = session::run(&run, &mut || self.pump())?;
        let seconds = now() - start;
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
        self.release_left("after the session");
        if ended.stopped {
            return Ok(Duration::ZERO);
        }
        if seconds < FAST_SECONDS && result.is_none() {
            self.fast_failures += 1;
            self.log.line(&format!(
                "fast failure {} of {FAST_MAX}: see {}",
                self.fast_failures,
                files.log.display()
            ));
            if self.fast_failures >= FAST_MAX {
                self.fast_failures = 0;
                let why = format!(
                    "{FAST_MAX} sessions in a row ended in less than {FAST_SECONDS} s with no RESULT line (last log: {})",
                    files.log.display()
                );
                self.self_stop(&why);
                let text =
                    status::one_line("text", &why).unwrap_or_else(|_| "fast failures".into());
                self.set_status(json!({"state": "stopped", "text": text}));
                return Ok(Duration::ZERO);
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
        Ok(Duration::from_secs(sleep))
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
