//! `coor agent new` (NeoTech/agent-swarm#497): one command for a wrapped or a headless agent; the broker of `coor join`, the sign-in of `coor login`, the steps of `coor agent init`, then `coor doctor` and `coor preflight`; presence and notes routes of docs/protocol.md.

use std::io::{Read, Write};
use std::path::Path;

use crate::credentials::Token;
use crate::error::{CoorError, EXIT_FAILURE};
use crate::preflight_tool::Tool;
use crate::prompt_ui::{missing, Prompter};
use crate::settings::{self, Settings};

use super::broker::{self, Hooks, SignIn};
use super::env_file::{self as keys, AgentEnv};
use super::init;
use super::init_args::InitArgs;
use super::layout::{self, path_text, Layout};
use super::new_args::{self, Mode, NewArgs};
use super::new_checks;
use super::new_wrap::{self, Done};
use super::wrap_files::{self as files, WRAP_ENV};

fn write(out: &mut dyn Write, text: &str) -> Result<(), CoorError> {
    writeln!(out, "{text}").map_err(|err| CoorError::Io(format!("cannot write the report: {err}")))
}

/// The mode of an existing folder: agent.env is headless, wrap.env is wrap.
pub(super) fn folder_mode(layout: &Layout) -> Option<Mode> {
    if layout.env_file().is_file() {
        Some(Mode::Headless)
    } else if layout.root.join(WRAP_ENV).is_file() {
        Some(Mode::Wrap)
    } else {
        None
    }
}

/// The broker: the flags, the config.toml of the agent, your own settings,
/// else the `.coor.toml` of the channel as `coor join` finds it.
fn broker_of(
    args: &NewArgs,
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
    ask: &mut Option<&mut Prompter>,
    out: &mut dyn Write,
) -> Result<(String, crate::channel::Channel), CoorError> {
    let old = broker::read_config(home)?;
    let overrides = settings::Overrides {
        channel: args.channel.as_ref().map(|c| c.as_str().to_string()),
        ..Default::default()
    };
    if args.worker_url.is_some() || old.is_some() || settings::load(&overrides, env).is_ok() {
        return broker::choose(
            (args.worker_url.as_deref(), args.channel.as_ref()),
            old.as_ref(),
            env,
        );
    }
    let repo = match (args.channel.clone(), ask.as_deref_mut()) {
        (Some(repo), _) => repo,
        (None, Some(p)) => p.ask(out, "Channel of the agent (owner/repo)", &|text| {
            crate::channel::Channel::parse(text).map_err(|_| "type owner/repo".to_string())
        })?,
        (None, None) => {
            return Err(missing(
                "--channel <owner/repo>",
                "no coor settings here: the repository of the broker, as for coor join",
            ))
        }
    };
    crate::join::discover_broker(repo.as_str())
}

/// The token source for the summary. No token text.
fn token_source(args: &NewArgs) -> String {
    match &args.token_file {
        Some(file) => format!("the file {file}"),
        None => "the stored token, else the GitHub sign-in of coor login".into(),
    }
}

/// Run `coor agent new`. `ask` is `Some` with `--interactive`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    given: &NewArgs,
    env: &dyn Fn(&str) -> Option<String>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    diag: &mut dyn Write,
    mut ask: Option<&mut Prompter>,
    sign_in: SignIn,
) -> Result<u8, CoorError> {
    let mut args = given.clone();
    let agents = layout::agents_dir(args.agents_dir.as_deref(), env)?;
    new_checks::no_link(&agents, &args.name)?;
    let layout = Layout::new(&agents, &args.name)?;
    let found = folder_mode(&layout);
    if let (Some(flag), Some(found)) = (args.mode, found) {
        if flag != found {
            return Err(CoorError::Config(format!(
                "{} is a {} agent; use --mode {} or a new name",
                layout.root.display(),
                found.name(),
                found.name()
            )));
        }
    }
    let mode = match (args.mode.or(found), ask.as_deref_mut()) {
        (Some(mode), _) => mode,
        // One kind only: no question.
        (None, Some(_)) if cfg!(windows) => Mode::Headless,
        (None, Some(p)) => Mode::from_flag(&p.choose(out, "Kind of agent", &Mode::NAMES)?)?,
        (None, None) if layout.coor_home().is_dir() || args.home.is_some() => {
            return Err(missing(
                "--mode wrap|headless",
                "the folder has no agent.env and no wrap.env yet, for example after an access request that waits: run the first coor agent new command again",
            ))
        }
        (None, None) => return Err(missing("--mode wrap|headless", "the kind of agent")),
    };
    args.mode = Some(mode);
    new_args::check_mode(&args)?;
    if cfg!(windows) && mode == Mode::Wrap {
        return Err(CoorError::Usage(
            "coor agent new --mode wrap is not supported on Windows: coor wrap needs Linux or macOS; use --mode headless, or WSL".into(),
        ));
    }
    let plan = match mode {
        Mode::Wrap => Some(new_wrap::plan(&args, layout.clone(), env)?),
        Mode::Headless => None,
    };
    let folder_tool = match &plan {
        Some(plan) => plan.tool,
        None => AgentEnv::read(&layout.env_file())?
            .and_then(|e| e.get(keys::TOOL).map(str::to_string))
            .map(|name| Tool::from_flag(&name))
            .transpose()?,
    };
    let names: Vec<&str> = Tool::ALL.iter().map(|t| t.name()).collect();
    let tool = match (args.tool.or(folder_tool), ask.as_deref_mut()) {
        (Some(tool), _) => tool,
        (None, Some(p)) => Tool::from_flag(&p.choose(out, "Tool of the agent", &names)?)?,
        (None, None) => {
            return Err(missing(
                "--tool claude|codex|grok|agy",
                "the program of the agent",
            ))
        }
    };
    args.tool = Some(tool);
    let home = plan
        .as_ref()
        .map_or_else(|| layout.coor_home(), |p| p.home.clone());
    if let (Some(p), Some(_), None) = (ask.as_deref_mut(), &plan, &args.direct_from) {
        let has_table = super::config_file::read_text(&home)?
            .and_then(|text| toml::from_str::<toml::Table>(&text).ok())
            .is_some_and(|t| t.contains_key("wrap"));
        if !has_table {
            let ids = p.ask(
                out,
                "Senders whose direct messages coor wrap types (agent ids, separated by spaces; empty: nudges only)",
                &|text| {
                    let ids: Vec<String> = text.split_whitespace().map(str::to_string).collect();
                    match ids.iter().find(|id| !new_args::sender(id)) {
                        Some(bad) => Err(format!("{bad} is not an agent id")),
                        None => Ok(ids),
                    }
                },
            )?;
            args.direct_from = Some(ids);
        }
    }
    let (worker, channel) = broker_of(&args, &home, env, &mut ask, out)?;
    args.worker_url = Some(worker.clone());
    args.channel = Some(channel.clone());
    let role = args.role.clone().unwrap_or_else(|| "worker".into());

    if let Some(p) = ask {
        let mut rows = vec![
            ("agent", args.name.clone()),
            ("mode", mode.name().to_string()),
            ("tool", tool.name().to_string()),
            ("broker", worker.clone()),
            ("channel", channel.as_str().to_string()),
            ("folder", layout.root.display().to_string()),
            ("COOR_HOME", home.display().to_string()),
            ("token", token_source(&args)),
            ("sign-in role", role.clone()),
        ];
        if mode == Mode::Wrap {
            let ids = args.direct_from.clone().unwrap_or_default();
            rows.push((
                "direct_from",
                if ids.is_empty() {
                    "none (nudges only)".into()
                } else {
                    ids.join(" ")
                },
            ));
            if let Some(dir) = &args.workdir {
                rows.push(("work folder", dir.clone()));
            }
        }
        if !p.confirm(out, &format!("coor agent new {}:", args.name), &rows)? {
            write(
                out,
                &format!("agent {}: not confirmed; nothing changed", args.name),
            )?;
            return Ok(EXIT_FAILURE);
        }
    }

    let force = args.force;
    let gate = |settings: &Settings, token: &Token, agent: &str| {
        new_checks::check_id((settings, token, agent), &layout, force)
    };
    let hooks = Hooks {
        role: Some(role),
        sign_in,
        gate: &gate,
    };
    let done = match &plan {
        Some(plan) => new_wrap::run(
            &args,
            plan,
            tool,
            (&worker, &channel),
            &hooks,
            stdin,
            out,
            diag,
        )?,
        None => headless(&args, &hooks, &home, env, stdin, out, diag)?,
    };
    let code = match done {
        Done::Waits(message) => {
            write(out, &format!("agent {}: {message}", args.name))?;
            write(out, &format!(
                "agent {}: the folder and config.toml are ready; after the approval, run the same coor agent new command again: it continues from here",
                args.name
            ))?;
            return Ok(EXIT_FAILURE);
        }
        Done::Code(code) => code,
    };
    if args.check {
        return Ok(code);
    }
    let doctor_ok = doctor(&home, env, out, diag)?;
    match mode {
        Mode::Headless => write(
            out,
            &format!("next: coor agent service install {}", args.name),
        )?,
        Mode::Wrap => wrapped(&layout, &home, tool, env, out)?,
    }
    Ok(if doctor_ok { code } else { EXIT_FAILURE })
}

/// The steps of `coor agent init`, through its own function.
#[allow(clippy::too_many_arguments)]
fn headless(
    args: &NewArgs,
    hooks: &Hooks,
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<Done, CoorError> {
    let init_args = InitArgs {
        help: false,
        name: args.name.clone(),
        tool: args.tool,
        repo: args.repo.clone(),
        fork: args.fork.clone(),
        token_stdin: args.token_stdin,
        token_file: args.token_file.clone(),
        tool_config_dir: args.tool_config_dir.clone(),
        from_cursor: args.from_cursor.clone(),
        pace: args.pace,
        check: args.check,
        agents_dir: args.agents_dir.clone(),
        git_base: args.git_base.clone(),
        worker_url: args.worker_url.clone(),
        channel: args.channel.clone(),
    };
    match init::run_with(&init_args, hooks, env, stdin, out, diag) {
        Ok(code) => Ok(Done::Code(code)),
        Err(err) if crate::access::waiting(&err).is_some() => {
            let message = crate::access::waiting(&err).unwrap_or_default().to_string();
            if broker::read_config(home)?.is_none() {
                let config = broker::AgentConfig {
                    worker_url: args.worker_url.clone().unwrap_or_default(),
                    channel: args
                        .channel
                        .clone()
                        .ok_or_else(|| CoorError::Usage("no channel".into()))?,
                    agent_id: None,
                };
                super::config_file::write_config(home, &config)?;
            }
            Ok(Done::Waits(message))
        }
        Err(err) => Err(err),
    }
}

/// Run `coor doctor` with the COOR_HOME of the agent and print its result.
fn doctor(
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<bool, CoorError> {
    let words = vec!["--home".to_string(), path_text(home)?];
    match crate::doctor::run(&words, &init::preflight_env(env, None), diag) {
        Ok(text) => {
            write(
                out,
                &format!("doctor: {}", text.trim_end().replace('\n', "\ndoctor: ")),
            )?;
            Ok(true)
        }
        Err(err) => {
            write(out, &format!("doctor: FAILED: {err}"))?;
            Ok(false)
        }
    }
}

/// The preflight and the start line of a wrapped agent.
fn wrapped(
    layout: &Layout,
    home: &Path,
    tool: Tool,
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    out.flush()
        .map_err(|err| CoorError::Io(format!("cannot write the report: {err}")))?;
    let words = vec![
        "--tool".into(),
        tool.name().into(),
        "--home".into(),
        path_text(home)?,
    ];
    if let Err(err) = crate::preflight::run(&words, &init::preflight_env(env, None)) {
        write(out, &format!("preflight: {err}"))?;
    }
    let state = AgentEnv::read(&layout.root.join(WRAP_ENV))?.unwrap_or_default();
    let work = state.get(files::WORK_DIR).unwrap_or_default();
    let line = files::command(&path_text(home)?, tool, &files::tool_args(&state));
    write(
        out,
        &format!("start: cd {} && {line}", files::sh_quote(work)),
    )?;
    write(
        out,
        &format!(
            "start: or run {}",
            layout.root.join(files::START_FILE).display()
        ),
    )?;
    if !new_wrap::has_profile(home, tool) {
        write(out, &format!(
            "note: coor wrap has no profile for {0}: it types no nudge and no direct message into the session until [wrap.tool.{0}] is in {1} (docs/wrap.md)",
            tool.name(),
            home.join(crate::settings::CONFIG_FILE).display()
        ))?;
    }
    if !new_wrap::can_guard(home, tool) {
        write(out, &format!(
            "note: coor wrap has no deny rule format for {0}: it refuses to start it until unguarded = [\"{0}\"] is in [wrap.deny] of {1} (docs/wrap.md, \"Deny policy\")",
            tool.name(),
            home.join(crate::settings::CONFIG_FILE).display()
        ))?;
    }
    Ok(())
}
