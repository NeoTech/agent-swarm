//! `coor agent run` of NeoTech/agent-swarm#330: the loop of one headless agent, with its one monitor in the same process; the pause rules (STOP and PAUSE files (#537), HOLD, FREEZE, DAILY_MAX, fast failures) follow the fleet loop notes of #328 and #330.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use serde_json::{json, Value};

use crate::credentials;
use crate::cursor::Cursor;
use crate::error::CoorError;
use crate::http::Client;
use crate::monitor::Rest;
use crate::preflight_tool::Tool;
use crate::settings::{self, Overrides};
use crate::status::{self, Action};
use crate::tool_session;

use super::env_file::{self as keys, AgentEnv};
use super::extras;
use super::holds::Holds;
use super::layout::{self, Layout};
use super::listen::{self, Event};
use super::record::{self, Log};
use super::run_args::RunArgs;
use super::signals;

/// The file of the holds in force, in the agent folder.
pub const HOLDS_FILE: &str = "holds.json";

/// The variables that the loop and its sessions never take from the shell:
/// the settings come from the agent folder.
pub const COOR_VARS: [&str; 5] = [
    settings::ENV_HOME,
    settings::ENV_WORKER_URL,
    settings::ENV_CHANNEL,
    settings::ENV_AGENT_ID,
    // The loop and its preflight are not a session; each session gets its own value (#399).
    crate::session_guard::ENV_SESSION_HOME,
];

/// The state of the loop.
pub struct Loop<'a> {
    pub layout: Layout,
    pub me: String,
    pub client: Client,
    pub log: Log,
    pub events: Receiver<Event>,
    pub rest: Rest, // #688: shows if the monitor works on a frame
    pub holds: Holds,
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub agent_env: AgentEnv,
    pub tool: Tool,
    pub monitor_ended: Option<String>,
    /// #576: the lines kept at the settle limit or after a failed write.
    pub kept: listen::Kept,
    /// The pause reason that the log and the status show now.
    pub shown_pause: Option<String>,
    pub shown_cap: bool,
    pub shown_env_error: bool,
    pub status_failed: bool,
    pub fast_failures: u32,
    pub short_stops: u32, // #682: the short STOPPED sessions in a row
    /// #528: the leases that the end of a held session released; the next pause status names them.
    pub released_unshown: usize,
    pub gh_login: Option<String>, // #623: the last login that `gh` gave, for a stop with no network
    /// The session status and the time of its last send (#357); `None` outside a session.
    pub session_beat: Option<super::beat::Beat>,
    /// The UPDATE order that waits for an idle loop (#652).
    pub update: super::update::Update,
}

/// Each variable of the shell, without the coor settings and the markers of
/// a tool session that started this loop.
pub fn hidden_vars() -> Vec<String> {
    Tool::ALL
        .iter()
        .flat_map(|tool| crate::preflight_tool::builtin(*tool).markers)
        .chain(COOR_VARS.iter().map(|v| v.to_string()))
        .collect()
}

/// Run `coor agent run`. The answer is the exit code.
pub fn run(args: &RunArgs, env: &dyn Fn(&str) -> Option<String>) -> Result<u8, CoorError> {
    let agents = layout::agents_dir(args.agents_dir.as_deref(), env)?;
    let layout = Layout::new(&agents, &args.name)?;
    let agent_env = AgentEnv::read(&layout.env_file())?.ok_or_else(|| {
        CoorError::Config(format!(
            "{} does not exist: run coor agent init {} first",
            layout.env_file().display(),
            args.name
        ))
    })?;
    let tool = Tool::from_flag(agent_env.get(keys::TOOL).unwrap_or(""))?;
    let _lock = super::loop_lock::take(&layout)?;
    let clean = |key: &str| {
        if COOR_VARS.contains(&key) {
            None
        } else {
            env(key)
        }
    };
    let overrides = Overrides {
        home: Some(layout::path_text(&layout.coor_home())?),
        ..Overrides::default()
    };
    let settings = settings::load(&overrides, &clean)?;
    let me = settings.agent_id.clone().ok_or_else(|| {
        CoorError::Config(format!(
            "{} has no agent_id: run coor agent init {}",
            settings.home.display(),
            args.name
        ))
    })?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    // A different monitor on this folder: refuse now, not after a session.
    drop(Cursor::open(&settings.home, &settings.channel)?);
    let clone = PathBuf::from(agent_env.get(keys::CLONE).unwrap_or(""));
    if !clone.join(".git").exists() {
        return Err(CoorError::Config(format!(
            "the clone {} does not exist: run coor agent init {}",
            clone.display(),
            args.name
        )));
    }
    let config_dir =
        tool_session::login_folder(&clone, agent_env.get(keys::TOOL_CONFIG_DIR).unwrap_or(""));
    tool_session::check_tool(tool, &config_dir, env("PATH").as_deref())
        .map_err(CoorError::Config)?;
    let update = super::update::Update::default();
    // A missing or bad TOOL_ENV_FILE or FOCUS_FILE is refused at the start too (#468).
    extras::ready(&agent_env, &layout, tool, env, update.exe.as_deref())
        .map_err(CoorError::Config)?;
    let holds = Holds::read(&layout.root.join(HOLDS_FILE))?;
    signals::install();
    #[cfg(windows)]
    {
        // An old request is for a loop that ended. This loop holds the lock.
        let request = layout.root.join(super::loop_lock::STOP_REQUEST_FILE);
        let _ = std::fs::remove_file(&request);
        signals::watch(request);
    }
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    let log = Log::new(&layout.root, token.clone());
    let rest = Rest::default();
    let events = listen::start(settings, token, rest.clone());
    let mut agent = Loop {
        layout,
        me,
        client,
        log,
        events,
        rest,
        holds,
        env,
        agent_env,
        tool,
        monitor_ended: None,
        kept: Default::default(),
        shown_pause: None,
        shown_cap: false,
        shown_env_error: false,
        status_failed: false,
        session_beat: None,
        fast_failures: 0,
        short_stops: 0,
        released_unshown: 0,
        gh_login: None,
        update,
    };
    agent.log.line(&format!(
        "start: agent {} ({}) tool {} pid {}",
        agent.layout.name,
        agent.me,
        tool.name(),
        std::process::id()
    ));
    let result = agent.main(args.rounds);
    agent.release_left("at the end of the loop");
    // The lines that the monitor holds now: handle them before the exit.
    agent.pump();
    agent.log.line(&match &result {
        Ok(_) if signals::requested() => format!("end: {}", signals::name()),
        Ok(_) => "end".to_string(),
        Err(err) => super::soak::error_end(err),
    });
    if result.is_ok() && agent.update.restart && !signals::requested() {
        return agent.update.start_new_build();
    }
    result
}

impl Loop<'_> {
    pub fn holds_file(&self) -> PathBuf {
        self.layout.root.join(HOLDS_FILE)
    }

    /// A limit of agent.env, else its default.
    pub fn limit(&self, key: &str) -> u64 {
        self.agent_env
            .get(key)
            .filter(|v| keys::valid_limit(v))
            .and_then(|v| v.parse().ok())
            .or_else(|| {
                keys::LIMITS
                    .iter()
                    .find(|(k, _)| *k == key)
                    .and_then(|(_, v)| v.parse().ok())
            })
            .unwrap_or(60)
    }

    /// Send a status to the broker. A failure is one log line, once.
    pub fn status(&mut self, action: Action) {
        match status::apply(&self.client, &action) {
            Ok(_) => self.status_failed = false,
            Err(err) if !self.status_failed => {
                self.status_failed = true;
                self.log.line(&format!("cannot report the status: {err}"));
            }
            Err(_) => {}
        }
    }

    pub fn set_status(&mut self, body: Value) {
        self.status(Action::Set(body));
    }

    /// The reason of a pause: the STOP file, the PAUSE file (#537) or a
    /// stopping hold.
    pub(super) fn pause_reason(&self) -> Option<String> {
        if let Some(why) = self.layout.file_pause() {
            return Some(why);
        }
        self.pending_pause()
            .or_else(|| self.holds.stopping().map(|hold| hold.label()))
    }

    /// True while the loop must start no round. A change is logged and
    /// reported once.
    pub fn paused(&mut self) -> bool {
        let reason = self.pause_reason();
        if reason != self.shown_pause {
            match &reason {
                Some(why) => {
                    self.log.line(&format!("pause: {why}"));
                    // Issue #528: the status names the number of leases that the pause released.
                    let released = self.release_left("at the pause")
                        + std::mem::take(&mut self.released_unshown);
                    let why = crate::lease_release::stopped_text(why, released);
                    let text = status::one_line("text", &why).unwrap_or_else(|_| "paused".into());
                    self.set_status(json!({"state": "stopped", "text": text}));
                }
                None => {
                    self.log.line("pause ended: rounds start again");
                    self.status(Action::Clear(Some("stopped".into())));
                }
            }
            self.shown_pause = reason.clone();
        }
        reason.is_some()
    }

    /// Write the STOP file with the reason: no new session until a person removes it.
    pub fn self_stop(&mut self, why: &str) {
        let stop = self.layout.stop_file();
        let text = format!(
            "{} coor agent run: {why}\nFix the cause, then remove this file.\n",
            record::rfc3339(record::now())
        );
        if let Err(err) = std::fs::write(&stop, text) {
            self.log
                .line(&format!("cannot write {}: {err}", stop.display()));
        }
        self.log.line(&format!("self-stop: {why}"));
    }

    /// Read agent.env again. A bad file keeps the old values.
    fn reload(&mut self) -> bool {
        match AgentEnv::read(&self.layout.env_file()) {
            Ok(Some(env)) => {
                self.agent_env = env;
                self.shown_env_error = false;
            }
            Ok(None) | Err(_) if self.shown_env_error => return false,
            Ok(None) => {
                self.log.line("agent.env is gone: no new round");
                self.shown_env_error = true;
                return false;
            }
            Err(err) => {
                self.log.line(&format!("agent.env: {err}; no new round"));
                self.shown_env_error = true;
                return false;
            }
        }
        match Tool::from_flag(self.agent_env.get(keys::TOOL).unwrap_or("")) {
            Ok(tool) => self.tool = tool,
            Err(err) => {
                self.self_stop(&err.to_string());
                return false;
            }
        }
        let clone = PathBuf::from(self.agent_env.get(keys::CLONE).unwrap_or(""));
        let dir = self.agent_env.get(keys::TOOL_CONFIG_DIR).unwrap_or("");
        let config_dir = tool_session::login_folder(&clone, dir);
        if let Err(why) =
            tool_session::check_tool(self.tool, &config_dir, (self.env)("PATH").as_deref())
        {
            self.self_stop(&why);
            return false;
        }
        true
    }

    /// The main loop. `rounds` ends it after that number of sessions.
    fn main(&mut self, rounds: Option<u64>) -> Result<u8, CoorError> {
        let mut started = 0u64;
        loop {
            self.pump();
            if signals::requested() {
                return Ok(0);
            }
            if let Some(why) = self.monitor_ended.clone() {
                return Err(CoorError::Config(format!(
                    "the monitor of the agent ended: {why}"
                )));
            }
            if rounds.is_some_and(|n| started >= n) {
                self.log.line(&format!("done: {started} sessions"));
                return Ok(0);
            }
            // No session is in progress here. A pause does not stop an update.
            if self.update_step() {
                return Ok(0);
            }
            // The update can take minutes: a stop that came in that time
            // starts no session.
            if signals::requested() {
                return Ok(0);
            }
            if self.paused() || !self.reload() {
                if self.idle(Duration::from_secs(1)) {
                    return Ok(0);
                }
                continue;
            }
            if self.daily_cap() {
                if self.idle(Duration::from_secs(30)) {
                    return Ok(0);
                }
                continue;
            }
            let ready = self
                .files_ready()
                .and_then(|extras| Ok((self.preflight()?, extras)));
            let (level, extras) = match ready {
                Ok(ready) => ready,
                Err(retry) => {
                    if self.idle(Duration::from_secs(retry)) {
                        return Ok(0);
                    }
                    continue;
                }
            };
            // The preflight can take minutes: a pause file or a hold that
            // came in that time starts no session. No work starts none too (#696).
            if self.paused() || self.waited_for_work() {
                continue;
            }
            // A round that fails (a session that cannot start, a record
            // that cannot be written) is a fast failure, not the loop end:
            // a restart would only fail again.
            let sleep = match self.round(&level, &extras) {
                // A pause came just before the session start: no session.
                Ok(None) => continue,
                Ok(Some(sleep)) => {
                    started += 1;
                    sleep
                }
                Err(err) => {
                    started += 1;
                    // The `session` status of the failed round must not stay (#357).
                    let sleep = self.limit(keys::IDLE_SLEEP_S);
                    let until = record::rfc3339(record::now() + sleep as i64);
                    self.set_status(json!({"state": "sleeping", "until": until, "text": "the last round failed"}));
                    self.fast_failure(&format!("the round failed: {err}"));
                    Duration::from_secs(sleep)
                }
            };
            if !rounds.is_some_and(|n| started >= n) && self.idle(sleep) {
                return Ok(0);
            }
        }
    }
}
