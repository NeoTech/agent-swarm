//! `coor wrap` (NeoTech/agent-swarm#446, #480): run a tool in a pseudo-terminal of coor, run the one monitor of the agent into a log file, and type a nudge or a direct message into the input field of the tool, or send it as a Claude Code channel event; the options follow `coor job` (#399).

pub mod channel;
pub mod classify;
pub mod config;
pub mod deliver;
pub mod deny;
pub mod feed;
pub mod headless;
pub mod input;
pub mod invisible;
pub mod log_file;
pub mod model;
mod options;
pub mod pace;
pub mod paste;
pub mod preflight;
mod preflight_inflight;
mod preflight_run;
pub mod pty;
mod pty_keys;
mod pty_start;
mod raw;
pub mod remote;
pub mod report;
pub mod screen;
pub mod stop;
pub mod write;

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use crate::client_kind::ClientKind;
use crate::error::CoorError;
use crate::settings::{self, Overrides};

use classify::{nudge_text, Receiver};
use config::Deliver;
use deliver::{Deliverer, Timings};
use feed::Feed;
pub use options::{parse, tool_name, WrapArgs, USAGE};
use raw::RawMode;
pub use report::{channel_line, end_lines, quiet_rule, start_line, Start};

/// The environment variable that turns on the trace of the input kinds.
pub const TRACE_ENV: &str = "COOR_WRAP_TRACE";

/// The wait for a monitor that ends at once (an other monitor holds the cursor).
const START_WAIT: Duration = Duration::from_millis(1500);

/// The client kind that the stream of the wrap names (#463): the tool profile, and if nudges
/// are typed. With no profile coor types nothing, so the nudges are off.
pub fn client_kind(config: &config::WrapConfig, profile: Option<&screen::Profile>) -> ClientKind {
    ClientKind::wrap(
        profile.map(|profile| profile.name.as_str()),
        config.nudge && profile.is_some(),
    )
}

/// The environment of the program: the settings folder and the log, and
/// the settings that were given as flags.
pub fn child_env(home: &Path, log: &Path, flags: &Overrides) -> Vec<(String, String)> {
    let mut env = vec![
        (settings::ENV_HOME.to_string(), home.display().to_string()),
        ("COOR_WRAP_LOG".to_string(), log.display().to_string()),
    ];
    for (key, value) in [
        (settings::ENV_WORKER_URL, &flags.worker_url),
        (settings::ENV_CHANNEL, &flags.channel),
        (settings::ENV_AGENT_ID, &flags.agent_id),
    ] {
        if let Some(value) = value {
            env.push((key.to_string(), value.clone()));
        }
    }
    env
}

/// The coor file of this process. Read it one time, at the start: after an
/// install `current_exe` names a deleted file on Linux (#697).
pub(crate) fn own_exe() -> Option<PathBuf> {
    std::env::current_exe().and_then(std::path::absolute).ok()
}

/// Run `coor wrap`: the exit code of the program.
pub fn run(words: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<u8, CoorError> {
    let Some(args) = parse(words)? else {
        let mut out = std::io::stdout().lock();
        out.write_all(format!("{USAGE}\n{}", crate::args::SETTINGS_USAGE).as_bytes())
            .and_then(|()| out.flush())
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))?;
        return Ok(0);
    };
    let exe = own_exe();
    let settings = settings::load(&args.overrides, env)?;
    let agent_id = settings.agent_id.clone().ok_or_else(|| {
        CoorError::Config(format!(
            "no agent id: set agent_id in {}, {} or --agent-id",
            settings.home.join(settings::CONFIG_FILE).display(),
            settings::ENV_AGENT_ID
        ))
    })?;
    let config = config::load(&settings.home)?;
    let tool = tool_name(&args);
    let profile = config.profile(&tool);
    let channel = args.deliver.unwrap_or(config.deliver) == Deliver::Channel;
    if channel && args.headless {
        return Err(CoorError::Config(
            "--headless cannot use the channel delivery: claude shows a warning dialog at each start and no person can accept it. Give --deliver type".into(),
        ));
    }
    if channel {
        channel::session::check_tool(profile.as_ref(), &tool)?;
    }
    let token =
        crate::credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    // The checks read the credentials again: a later change of config.toml does
    // not change the broker of this session (#649). A read-only folder goes on.
    if let Err(err) = crate::credentials::keep_brokers(&settings.home) {
        eprintln!("coor wrap: the credentials file does not get its broker address: {err}");
    }
    let home: PathBuf = std::path::absolute(&settings.home).map_err(|err| {
        CoorError::Io(format!("cannot resolve {}: {err}", settings.home.display()))
    })?;
    // Before the monitor: a tool whose deny rules cannot be applied does not start (#522).
    // The rule folder changes only after the monitor started (see the commit below).
    let guard = deny::prepare(&config.deny, &tool, &args.program, &home, env)?;
    let log_path = home.join("wrap").join("monitor.log");
    let log = feed::Log::open(&log_path)?;
    let _ = log.line(&guard.line);
    eprintln!("{}", guard.line);
    let log_text = log_path.display().to_string();
    let checks = preflight::Checks {
        start: config.preflight,
        tasks: config.nudge,
        can_tell: profile.is_some(),
    };
    // Each check asks the channel of this session, also after a change of
    // config.toml (#579).
    let session = Overrides {
        home: None,
        worker_url: Some(settings.endpoint.base_url()?),
        channel: Some(settings.channel.as_str().to_string()),
        agent_id: Some(agent_id.clone()),
    };
    let (channel_gate, pty_gate, review_only) =
        preflight::prepare(exe.clone(), checks, &tool, &home, &session, &log);
    let timings = Timings {
        quiet_limit: config.quiet_limit,
        ..Timings::default()
    };
    let mut deliverer = Deliverer::new(timings, config.nudge.then(|| nudge_text(&log_text)))
        .type_when_busy(config.type_when_busy(profile.as_ref()))
        .paste_mark(profile.as_ref().and_then(|p| p.paste_mark.clone()))
        .queued_hint(pace::queued_hint(profile.as_ref()));
    let remote_name = agent_id.clone();
    let me = Receiver {
        agent_id,
        now: 0,
        direct_from: config.direct_from.clone(),
    };
    let kind = client_kind(&config, profile.as_ref()).with_deny(guard.version);
    // The monitor holds its message lines until the tool runs: a start step below that fails
    // drops `opener`, and the monitor ends before its cursor moves (#546).
    let (rx, opener) = feed::start(settings, token, me, log.clone(), kind, channel);
    let mut early = Vec::new();
    // A second monitor on the same cursor ends at once: refuse before the start.
    let deadline = Instant::now() + START_WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(Feed::Action(action)) => deliverer.push(action),
            Ok(event @ Feed::Event(..)) => early.push(event),
            Ok(Feed::Notice(t)) if channel => early.push(Feed::Notice(t)),
            Ok(Feed::Notice(t)) => deliverer.notice(t),
            Ok(Feed::Ended(why)) => {
                return Err(CoorError::Config(format!(
                    "the monitor of the agent ended before the start: {why}"
                )))
            }
            Err(RecvTimeoutError::Timeout) => break,
            Err(RecvTimeoutError::Disconnected) => {
                return Err(CoorError::Io(
                    "the monitor of the agent ended before the start".into(),
                ))
            }
        }
    }
    // This start holds the monitor now: only now can it change the rules of the agent.
    guard.change.commit()?;
    if review_only {
        if channel {
            early.insert(0, Feed::Notice(preflight::REVIEW_ONLY_NOTICE.into()));
        } else {
            deliverer.notice(preflight::REVIEW_ONLY_NOTICE.into());
        }
    }
    let typing = match &profile {
        Some(profile) => format!("tool profile {}", profile.name),
        None => format!("no profile for '{tool}': nothing is typed"),
    };
    let busy = if config.type_when_busy(profile.as_ref()) {
        "typed during a turn"
    } else {
        "held during a turn"
    };
    let (mut program, mut feed, mut session) = (args.program.clone(), rx, None);
    if args.headless {
        // Before the deny rules: their option takes each word after it.
        let setting = if args.no_remote_control {
            &remote::RemoteControl::Off
        } else {
            &config.remote_control
        };
        let (words, line) = remote::words(setting, profile.as_ref(), &tool, &program, &remote_name);
        program.extend(words);
        let _ = log.line(&line);
        eprintln!("{line}");
    }
    program.extend(guard.args);
    if channel {
        let options = channel::route::Options {
            nudge: config.nudge.then(|| nudge_text(&log_text)),
            wait: config.channel_wait,
        };
        let note = log.clone();
        let note = Box::new(move |line: &str| {
            let _ = note.line(line);
        });
        let own = channel::session::Own {
            exe: exe.as_deref(),
            home: &home,
        };
        let started = channel::session::start_gated(
            &own,
            &program,
            feed,
            early,
            options,
            note,
            channel_gate,
        )?;
        let line = channel_line(&started.config, config.channel_wait);
        let _ = log.line(&line);
        eprintln!("{line}");
        (program, feed, session) = (started.program, started.feed, Some(started.session));
    }
    // A tool that loses input during a turn has no limit (#477).
    let quiet = quiet_rule(
        config
            .quiet_limit
            .filter(|_| config.type_when_busy(profile.as_ref())),
    );
    let start = start_line(&Start {
        log: &log_text,
        typing: &typing,
        senders: config.direct_from.len(),
        busy,
        quiet: &quiet,
        channel: channel.then_some(config.channel_wait),
    });
    let _ = log.line(&start);
    eprintln!("{start}");
    let mut child_env = child_env(&home, &log_path, &args.overrides);
    let screen_file = log_path.with_file_name(headless::SCREEN_FILE);
    if args.headless {
        let (key, value) = headless::TERM;
        child_env.push((key.into(), value.into()));
        for line in headless::start_lines(&tool, &screen_file) {
            let _ = log.line(&line);
            eprintln!("{line}");
        }
    }
    let mut note = |line: &str| {
        let _ = log.line(line);
    };
    let run = pty::Run {
        program: &program,
        env: &child_env,
        profile,
        deliverer,
        feed,
        note: &mut note,
        trace: env(TRACE_ENV).as_deref() == Some("1"),
        before_enter: None,
        on_spawn: Some(Box::new(move || opener.open())),
    };
    let raw = if !args.headless && std::io::stdin().is_terminal() {
        Some(RawMode::on()?)
    } else {
        None
    };
    let (terminal, saver, stop) = if args.headless {
        let stop = stop::install()?;
        let (terminal, saver) = headless::terminal(screen_file, log.clone());
        (terminal, Some(saver), Some(stop))
    } else {
        let terminal = pty::Terminal {
            input: Box::new(std::io::stdin()),
            output: Box::new(std::io::stdout()),
            size: Box::new(|| crossterm::terminal::size().ok()),
        };
        (terminal, None, None)
    };
    let outcome = pty::run_gated(run, terminal, pty_gate, stop);
    if let Some(saver) = saver {
        saver.finish();
    }
    // The terminal of the user is restored before the end lines.
    drop(raw);
    let end = session.map(channel::session::Session::finish);
    let mut outcome = outcome?;
    if let Some(end) = &end {
        outcome.monitor_ended = outcome.monitor_ended.or(end.monitor_ended.clone());
    }
    let unread = end.and_then(|end| channel::session::end_line(&end, &log_text));
    for line in end_lines(&outcome, &log_text).into_iter().chain(unread) {
        let _ = log.line(&line);
        eprintln!("{line}");
    }
    Ok(outcome.code)
}

#[cfg(test)]
#[path = "mod_tests.rs"]
pub(crate) mod tests;

#[cfg(all(test, unix))]
#[path = "pty_tests.rs"]
mod pty_tests;

#[cfg(all(test, unix))]
#[path = "pty_resize_tests.rs"]
mod pty_resize_tests;

#[cfg(all(test, unix))]
#[path = "pty_input_tests.rs"]
mod pty_input_tests;

#[cfg(all(test, unix))]
#[path = "pty_busy_tests.rs"]
mod pty_busy_tests;

#[cfg(all(test, unix))]
#[path = "pty_shown_tests.rs"]
mod pty_shown_tests;

#[cfg(all(test, unix))]
#[path = "pty_stall_tests.rs"]
mod pty_stall_tests;

#[cfg(all(test, unix))]
#[path = "pty_enter_tests.rs"]
mod pty_enter_tests;

#[cfg(all(test, unix))]
#[path = "pty_field_tests.rs"]
mod pty_field_tests;

#[cfg(all(test, unix))]
#[path = "pty_other_text_tests.rs"]
mod pty_other_text_tests;

#[cfg(all(test, unix))]
#[path = "pty_paste_tests.rs"]
mod pty_paste_tests;

#[cfg(all(test, unix))]
#[path = "pty_open_paste_tests.rs"]
mod pty_open_paste_tests;

#[cfg(all(test, unix))]
#[path = "pty_cut_mark_tests.rs"]
mod pty_cut_mark_tests;

#[cfg(all(test, unix))]
#[path = "pty_suggestion_tests.rs"]
mod pty_suggestion_tests;

#[cfg(all(test, unix))]
#[path = "pty_codex_tests.rs"]
mod pty_codex_tests;
