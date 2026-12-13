//! `coor agent new --mode wrap` (NeoTech/agent-swarm#497): the folder of a wrapped agent with the steps of `coor agent init` (folders, token, config.toml, message position, clone) plus `[wrap]`, the skill and start.sh; `[wrap]` keys of docs/wrap.md.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::channel::Channel;
use crate::error::CoorError;
use crate::preflight_tool::Tool;

use super::broker::{self, AgentConfig, Hooks};
use super::config_file::{self, WrapWant};
use super::env_file::AgentEnv;
use super::git::{self, Remotes};
use super::init::{ensure_dir, path_text, Report, GITHUB};
use super::layout::{self, Layout};
use super::new_args::NewArgs;
use super::wrap_files::{self as files, WRAP_ENV};

/// What a wrapped agent needs before a write: from the flags, then wrap.env.
pub(super) struct Plan {
    pub layout: Layout,
    pub old: Option<AgentEnv>,
    pub home: PathBuf,
    pub tool: Option<Tool>,
    pub tool_args: Vec<String>,
}

/// The clone: the repository, the fork and the clone base.
type CloneOf = (Channel, Option<Channel>, String);

/// Read the folder and the flags. Nothing is written.
pub(super) fn plan(args: &NewArgs, layout: Layout) -> Result<Plan, CoorError> {
    let old = AgentEnv::read(&layout.root.join(WRAP_ENV))?;
    let from_env = |key: &str| {
        old.as_ref()
            .and_then(|e| e.get(key))
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    let home = match args.home.clone().or_else(|| from_env(files::COOR_HOME)) {
        Some(dir) => layout::real_path(Path::new(&dir))?,
        None => layout.coor_home(),
    };
    let tool = match (args.tool, from_env(files::TOOL)) {
        (Some(tool), _) => Some(tool),
        (None, Some(name)) => Some(Tool::from_flag(&name)?),
        (None, None) => None,
    };
    let mut tool_args = match &args.tool_args {
        Some(words) => words.clone(),
        None => old.as_ref().map(files::tool_args).unwrap_or_default(),
    };
    if args.skip_permissions && !tool_args.iter().any(|w| w == SKIP) {
        tool_args.insert(0, SKIP.into());
    }
    Ok(Plan {
        layout,
        old,
        home,
        tool,
        tool_args,
    })
}

/// The work folder: the clone of `--repo` (default: the channel), or the
/// existing folder of `--workdir`. A later run takes them from wrap.env.
fn work_of(
    args: &NewArgs,
    plan: &Plan,
    channel: &Channel,
) -> Result<(Option<CloneOf>, PathBuf), CoorError> {
    let from_env = |key: &str| {
        plan.old
            .as_ref()
            .and_then(|e| e.get(key))
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    let repo_of = |flag: &Option<Channel>, key| match flag {
        Some(repo) => Ok(Some(repo.clone())),
        None => from_env(key)
            .map(|name| Channel::option(key, &name))
            .transpose(),
    };
    let old_work = from_env(files::WORK_DIR).filter(|_| from_env(files::REPO).is_none());
    if let Some(dir) = args
        .workdir
        .clone()
        .or(old_work.filter(|_| args.repo.is_none()))
    {
        return Ok((None, layout::real_path(Path::new(&dir))?));
    }
    let repo = repo_of(&args.repo, files::REPO)?.unwrap_or_else(|| channel.clone());
    let fork = repo_of(&args.fork, files::FORK)?;
    let base = match (&args.git_base, from_env(files::GIT_BASE)) {
        (Some(base), _) => base.clone(),
        (None, Some(base)) => super::init_args::git_base(&base)?,
        (None, None) => GITHUB.to_string(),
    };
    let dir = plan.layout.clone_dir(&repo)?;
    Ok((Some((repo, fork, base)), dir))
}

/// The tool word of `--skip-permissions` (claude only).
pub const SKIP: &str = "--dangerously-skip-permissions";

/// The result of a run.
pub(super) enum Done {
    /// The exit code of a run that ended.
    Code(u8),
    /// The access request waits for an admin: the text of the broker.
    Waits(String),
}

/// Make the folder of a wrapped agent. `tool` is known here.
#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    args: &NewArgs,
    plan: &Plan,
    tool: Tool,
    (worker, channel): (&str, &Channel),
    hooks: &Hooks,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<Done, CoorError> {
    let layout = &plan.layout;
    if args.skip_permissions && tool != Tool::Claude {
        return Err(CoorError::Usage(
            "--skip-permissions is for claude only; give the flag of the tool after --".into(),
        ));
    }
    let (clone, work) = work_of(args, plan, channel)?;
    if clone.is_none() && !work.is_dir() {
        return Err(CoorError::Config(format!(
            "--workdir {} is not a folder",
            work.display()
        )));
    }
    let old_config = broker::read_config(&plan.home)?;
    let settings = broker::settings(&plan.home, worker, channel)?;
    let carried = args
        .from_cursor
        .as_deref()
        .map(|dir| super::start::carried(dir, &settings, args.check))
        .transpose()?;
    let new_token = match (args.token_stdin, args.token_file.as_deref()) {
        (true, _) => Some(broker::stdin_token(&settings, stdin)?),
        (false, Some(file)) => Some(super::token_file::file_token(&settings, Path::new(file))?),
        (false, None) => None,
    };
    let mut set = vec![
        (files::AGENT, args.name.clone()),
        (files::TOOL, tool.name().to_string()),
        (files::COOR_HOME, path_text(&plan.home)?),
        (files::WORK_DIR, path_text(&work)?),
    ];
    let remotes = clone.as_ref().map(|(repo, fork, base)| {
        set.push((files::REPO, repo.as_str().to_string()));
        set.push((
            files::FORK,
            fork.as_ref().map_or("", |f| f.as_str()).to_string(),
        ));
        set.push((files::GIT_BASE, base.clone()));
        Remotes {
            origin: git::url(base, fork.as_ref().unwrap_or(repo)),
            upstream: fork.as_ref().map(|_| git::url(base, repo)),
        }
    });
    let env_text = files::render(&files::env_of(&set, &plan.tool_args)?)?;
    let want = WrapWant {
        direct_from: args.direct_from.clone(),
        quiet_limit: args.quiet_limit,
    };

    let mut report = Report::new(args.check, out);
    ensure_dir(&layout.root, false, &mut report)?;
    ensure_dir(&plan.home, true, &mut report)?;
    let signed = broker::ensure(
        &settings,
        worker,
        &args.name,
        old_config.as_ref(),
        new_token,
        hooks,
        &mut report,
        diag,
    );
    let waits = match signed {
        Err(CoorError::Refused {
            status: 202,
            code,
            message,
        }) if code == "access_pending" => Some(message),
        other => {
            other?;
            None
        }
    };
    if waits.is_some() && old_config.is_none() {
        let config = AgentConfig {
            worker_url: worker.to_string(),
            channel: channel.clone(),
            agent_id: None,
        };
        let path = plan.home.join(crate::settings::CONFIG_FILE);
        if report.change(format!("write {}", path.display()))? {
            config_file::write_config(&plan.home, &config)?;
        }
    }
    ensure_wrap(&plan.home, &want, &mut report)?;
    if let Some(message) = waits {
        return Ok(Done::Waits(message));
    }
    super::start::ensure(&settings, carried.as_ref(), &mut report, diag)?;
    files::ensure_file(&layout.root.join(WRAP_ENV), &env_text, 0o600, &mut report)?;
    if let Some(remotes) = &remotes {
        for change in git::drift(&work, remotes)? {
            let what = match change {
                git::Change::Clone => {
                    format!("clone {} into {}", remotes.origin, work.display())
                }
                git::Change::AddUpstream => {
                    format!("add the remote upstream to {}", work.display())
                }
            };
            if report.change(what)? {
                git::apply(&work, remotes, change)?;
            }
        }
    }
    skill(&work, args.force, &mut report)?;
    let start = files::start_text(
        &args.name,
        &path_text(&work)?,
        &path_text(&plan.home)?,
        tool,
        &plan.tool_args,
    );
    files::ensure_file(
        &layout.root.join(files::START_FILE),
        &start,
        0o700,
        &mut report,
    )?;

    let count = report.count();
    let root = layout.root.display();
    let summary = match (args.check, count) {
        (true, 0) => format!("agent {}: no drift in {root}", args.name),
        (true, n) => format!("agent {}: {n} differences in {root}", args.name),
        (false, 0) => format!("agent {}: nothing to change in {root}", args.name),
        (false, n) => format!("agent {}: {n} changes in {root}", args.name),
    };
    report.line(&summary)?;
    if args.check {
        return Ok(Done::Code(u8::from(count > 0)));
    }
    Ok(Done::Code(0))
}

/// Write or repair `[wrap]` of config.toml.
fn ensure_wrap(home: &Path, want: &WrapWant, report: &mut Report) -> Result<(), CoorError> {
    let path = home.join(crate::settings::CONFIG_FILE);
    let Some(old) = config_file::read_text(home)? else {
        // Only `--check` of a new folder: the token step reported config.toml.
        return Ok(());
    };
    if let Some(text) = config_file::with_wrap(&old, want)? {
        if report.change(format!("set [wrap] in {}", path.display()))? {
            config_file::write_text(home, &text, true)?;
        }
    }
    Ok(())
}

/// Install the skill of `coor skill install` in the work folder. A file
/// that differs stays without `--force`: a line says so.
fn skill(work: &Path, force: bool, report: &mut Report) -> Result<(), CoorError> {
    let folder = Path::new(crate::skill::DEFAULT_FOLDER);
    let path = work.join(folder).join(crate::skill::FILE_NAME);
    let text = crate::skill::skill_text();
    let old = match std::fs::read(&path) {
        Ok(bytes) => Some(String::from_utf8_lossy(&bytes).replace("\r\n", "\n")),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            return Err(CoorError::Io(format!(
                "cannot read {}: {err}",
                path.display()
            )))
        }
    };
    match old {
        Some(old) if old == text => Ok(()),
        Some(_) if !force => report.line(&format!(
            "skill: {} differs from the skill of this coor; kept (check it, then run again with --force)",
            path.display()
        )),
        _ => {
            if report.change(format!("install the coor skill as {}", path.display()))? {
                crate::skill::install_in(work, folder, force)?;
            }
            Ok(())
        }
    }
}

/// The tool has a profile of coor wrap: built in (wrap/screen.rs: claude
/// only) or `[wrap.tool.<name>]` of config.toml.
pub(super) fn has_profile(home: &Path, tool: Tool) -> bool {
    if tool == Tool::Claude {
        return true;
    }
    config_file::read_text(home)
        .ok()
        .flatten()
        .and_then(|text| toml::from_str::<toml::Table>(&text).ok())
        .is_some_and(|table| {
            table
                .get("wrap")
                .and_then(|w| w.get("tool"))
                .and_then(|t| t.get(tool.name()))
                .is_some()
        })
}
