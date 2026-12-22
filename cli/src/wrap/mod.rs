//! `coor wrap` (NeoTech/agent-swarm#446, #480): run a tool in a pseudo-terminal of coor, run the one monitor of the agent into a log file, and type a nudge or a direct message into the input field of the tool, or send it as a Claude Code channel event; the options follow `coor job` (#399).

pub mod channel;
pub mod classify;
pub mod config;
pub mod deliver;
pub mod deny;
pub mod feed;
pub mod input;
pub mod invisible;
pub mod log_file;
pub mod model;
pub mod pace;
pub mod preflight;
mod preflight_run;
pub mod pty;
mod raw;
pub mod report;
pub mod screen;
pub mod write;

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use crate::args::{no_value, settings_option, unknown, Word, Words};
use crate::client_kind::ClientKind;
use crate::error::CoorError;
use crate::settings::{self, Overrides};

use classify::{nudge_text, Receiver};
use config::Deliver;
use deliver::{Deliverer, Timings};
use feed::Feed;
use raw::RawMode;
pub use report::{channel_line, end_lines, quiet_rule, start_line, Start};

/// The usage text of `coor wrap`.
pub const USAGE: &str = "\
Usage: coor wrap [--tool <name>] [--deliver <type|channel>] [settings] -- <program> [args...]

Run <program> (for example claude) in a pseudo-terminal of coor. The keys
and the screen of the user pass through. coor runs the one monitor of the
agent and appends each line to <home>/wrap/monitor.log. When a line for the
agent arrives, coor types a fixed nudge line and Enter into the input field
of the tool. A message of 'coor send --direct' from a sender in 'direct_from'
of [wrap] in config.toml is typed as it is (no control characters, at most
2000 characters, at most 15 minutes old). coor types only when the input
field shows and is empty and the user pressed no key. A direct message and
a nudge are typed also while the tool works on a turn, unless
'when_busy = \"hold\"' in [wrap]. 'quiet_limit' of [wrap] makes a nudge wait
for a quiet tool: seconds, or false for no limit (the old rule). The default
is 0: no wait.

  --tool <name>   the profile of the input field (default: the file name of
                  <program>). Built in: claude. Other profiles come from
                  [wrap.tool.<name>]. With no profile, coor types nothing
  --deliver <type|channel>
                  how a line reaches the tool (default: 'deliver' of
                  [wrap], else type). channel: only for the claude profile;
                  coor adds --mcp-config <file> and
                  --dangerously-load-development-channels server:coor to the
                  program, and sends each line as a channel event. Accept
                  the warning dialog of claude at each start

The tool gets the deny policy of [wrap.deny]: a built-in baseline (no force
push, no push to the default branch or to upstream, no gh merge or close, no
git reset --hard, no sudo, no curl, no ssh, rsync or other remote shell
and file transfer) and your commands. claude gets it as
--disallowedTools, codex as a file in $CODEX_HOME/rules. coor does not start
a tool whose rules it cannot apply, unless 'unguarded' names the tool.

The program gets COOR_HOME (the settings folder) and COOR_WRAP_LOG (the log
file). The exit code is the exit code of <program> (1 after a signal). A
headless session of coor agent run cannot run coor wrap.
";

/// The environment variable that turns on the trace of the input kinds.
pub const TRACE_ENV: &str = "COOR_WRAP_TRACE";

/// The wait for a monitor that ends at once (an other monitor holds the cursor).
const START_WAIT: Duration = Duration::from_millis(1500);

/// The options of `coor wrap`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WrapArgs {
    pub overrides: Overrides,
    pub tool: Option<String>,
    /// `--deliver`: it wins over `deliver` of `[wrap]` (#480).
    pub deliver: Option<Deliver>,
    pub program: Vec<String>,
}

/// Parse the words after `coor wrap`. `Ok(None)` asks for the help text.
pub fn parse(words: &[String]) -> Result<Option<WrapArgs>, CoorError> {
    let usage = || CoorError::Usage(USAGE.lines().next().unwrap_or_default().into());
    let split = words.iter().position(|w| w == "--");
    let mut parsed = WrapArgs::default();
    let mut options = Words::new(&words[..split.unwrap_or(words.len())]);
    while let Some(word) = options.next() {
        let Word::Option(name, inline) = word else {
            return Err(usage());
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                return Ok(None);
            }
            "tool" => {
                if parsed.tool.is_some() {
                    return Err(CoorError::Usage("--tool was given twice".into()));
                }
                let tool = options.value(&name, inline)?;
                if tool.is_empty() || tool.chars().any(char::is_control) {
                    return Err(CoorError::Usage("--tool needs a name".into()));
                }
                parsed.tool = Some(tool);
            }
            "deliver" => {
                let value = options.value(&name, inline)?;
                if parsed.deliver.is_some() {
                    return Err(CoorError::Usage("--deliver was given twice".into()));
                }
                parsed.deliver =
                    Some(Deliver::from_word(&value).ok_or_else(|| {
                        CoorError::Usage("--deliver must be type or channel".into())
                    })?);
            }
            _ if settings_option(&mut parsed.overrides, &mut options, &name, inline.clone())? => {}
            _ => return Err(unknown("wrap", &name)),
        }
    }
    parsed.program = split.map(|at| words[at + 1..].to_vec()).unwrap_or_default();
    if parsed.program.is_empty() {
        return Err(usage());
    }
    Ok(Some(parsed))
}

/// The tool name: `--tool`, else the file name of the program.
pub fn tool_name(args: &WrapArgs) -> String {
    args.tool.clone().unwrap_or_else(|| {
        args.program
            .first()
            .and_then(|program| Path::new(program).file_stem())
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default()
    })
}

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

/// Run `coor wrap`: the exit code of the program.
pub fn run(words: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<u8, CoorError> {
    let Some(args) = parse(words)? else {
        let mut out = std::io::stdout().lock();
        out.write_all(format!("{USAGE}\n{}", crate::args::SETTINGS_USAGE).as_bytes())
            .and_then(|()| out.flush())
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))?;
        return Ok(0);
    };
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
    if channel {
        channel::session::check_tool(profile.as_ref(), &tool)?;
    }
    let token = crate::credentials::load_channel(&settings.home, &settings.channel)?;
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
    let (on, can_tell) = (config.preflight, profile.is_some());
    let (channel_gate, pty_gate, review_only) =
        preflight::prepare(on, &tool, can_tell, &home, &args.overrides, &log);
    let timings = Timings {
        quiet_limit: config.quiet_limit,
        ..Timings::default()
    };
    let mut deliverer = Deliverer::new(timings, config.nudge.then(|| nudge_text(&log_text)))
        .type_when_busy(config.type_when_busy(profile.as_ref()))
        .paste_mark(profile.as_ref().and_then(|p| p.paste_mark.clone()))
        .queued_hint(pace::queued_hint(profile.as_ref()));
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
        let started = channel::session::start_gated(
            &home,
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
    let child_env = child_env(&home, &log_path, &args.overrides);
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
    let raw = if std::io::stdin().is_terminal() {
        Some(RawMode::on()?)
    } else {
        None
    };
    let terminal = pty::Terminal {
        input: Box::new(std::io::stdin()),
        output: Box::new(std::io::stdout()),
        size: Box::new(|| crossterm::terminal::size().ok()),
    };
    let outcome = pty::run_gated(run, terminal, pty_gate);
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
#[path = "pty_suggestion_tests.rs"]
mod pty_suggestion_tests;
