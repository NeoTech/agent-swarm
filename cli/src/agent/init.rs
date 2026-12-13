//! `coor agent init` of NeoTech/agent-swarm#329: make or check the agent folder, its COOR_HOME, agent.env and the clone, then run `coor preflight --tool`.

use std::io::{Read, Write};
use std::path::Path;

use crate::error::{CoorError, EXIT_FAILURE};
use crate::preflight_tool::Tool;

use super::broker;
use super::env_file::{self as keys, AgentEnv};
use super::git::{self, Remotes};
use super::init_args::InitArgs;
use super::layout::{self, Layout};
use super::start;

/// The default clone base.
pub const GITHUB: &str = "https://github.com";

/// The changes of one run. With `--check` each change is only reported.
pub struct Report<'a> {
    pub check: bool,
    count: usize,
    out: &'a mut dyn Write,
}

impl<'a> Report<'a> {
    /// A report with no change yet.
    pub fn new(check: bool, out: &'a mut dyn Write) -> Report<'a> {
        Report {
            check,
            count: 0,
            out,
        }
    }

    /// The number of changes (or differences with `--check`).
    pub fn count(&self) -> usize {
        self.count
    }

    /// Write one line that is not a change.
    pub fn line(&mut self, text: &str) -> Result<(), CoorError> {
        writeln!(self.out, "{text}")
            .map_err(|err| CoorError::Io(format!("cannot write the report: {err}")))
    }

    /// Report a change. True when the caller must make it (not `--check`).
    pub fn change(&mut self, what: String) -> Result<bool, CoorError> {
        self.count += 1;
        let word = if self.check { "drift" } else { "init" };
        writeln!(self.out, "{word}: {what}")
            .map_err(|err| CoorError::Io(format!("cannot write the report: {err}")))?;
        Ok(!self.check)
    }
}

fn io<'a>(what: &str, path: &'a Path) -> impl FnOnce(std::io::Error) -> CoorError + 'a {
    let what = what.to_string();
    move |err| CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
}

/// Make a private folder (mode 700). An existing COOR_HOME gets mode 700.
pub(super) fn ensure_dir(path: &Path, strict: bool, report: &mut Report) -> Result<(), CoorError> {
    match std::fs::symlink_metadata(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if report.change(format!("make the folder {}", path.display()))? {
                crate::cursor::create_private_dir(path)?;
            }
            Ok(())
        }
        Err(err) => Err(io("read", path)(err)),
        Ok(meta) if !meta.is_dir() => Err(CoorError::Config(format!(
            "{} must be a folder, not a file or a symbolic link",
            path.display()
        ))),
        Ok(_meta) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = _meta.permissions().mode() & 0o777;
                if strict
                    && mode != 0o700
                    && report.change(format!(
                        "set the mode of {} from {mode:o} to 700",
                        path.display()
                    ))?
                {
                    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
                        .map_err(io("change the mode of", path))?;
                }
            }
            let _ = strict;
            Ok(())
        }
    }
}

/// The host label: HOSTNAME, else the `hostname` program, as a-z 0-9 . -.
fn host_label(env: &dyn Fn(&str) -> Option<String>) -> String {
    let raw = env("HOSTNAME")
        .filter(|h| !h.trim().is_empty())
        .or_else(|| {
            let out = std::process::Command::new("hostname")
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output()
                .ok()?;
            out.status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
        })
        .unwrap_or_default();
    let label: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        .take(63)
        .collect();
    if label.is_empty() {
        "host".into()
    } else {
        label
    }
}

/// The config folder of the tool: its variable, else `<home>/<folder>`.
fn tool_config(tool: Tool, env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let (variable, folder) = tool.config_folder();
    let path = match variable.and_then(env).filter(|v| !v.is_empty()) {
        Some(dir) => layout::real_path(Path::new(&dir))?,
        None => layout::user_home(env)?.join(folder),
    };
    path_text(&path)
}

pub(super) fn path_text(path: &Path) -> Result<String, CoorError> {
    path.to_str()
        .map(str::to_string)
        .ok_or_else(|| CoorError::Config(format!("{} is not a UTF-8 path", path.display())))
}

/// Make agent.env match. Set keys follow the flags; the user keeps the
/// tool folder, the host label and valid limits.
fn ensure_env(
    path: &Path,
    old: Option<&AgentEnv>,
    set: &[(&str, String)],
    report: &mut Report,
) -> Result<(), CoorError> {
    let mut want = old.cloned().unwrap_or_default();
    for (key, value) in set {
        want.set(key, value);
    }
    for (key, value) in keys::LIMITS {
        if !want.get(key).is_some_and(keys::valid_limit) {
            want.set(key, value);
        }
    }
    let text = want.render()?;
    let changed: Vec<&str> = keys::KEYS
        .iter()
        .copied()
        .filter(|key| old.and_then(|o| o.get(key)) != want.get(key))
        .collect();
    let what = match old {
        None => format!("write {}", path.display()),
        Some(_) if changed.is_empty() => return Ok(()),
        Some(_) => format!("set {} in {}", changed.join(", "), path.display()),
    };
    if report.change(what)? {
        let temp = path.with_extension("env.tmp");
        std::fs::write(&temp, text).map_err(io("write", &temp))?;
        std::fs::rename(&temp, path).map_err(io("replace", path))?;
    }
    Ok(())
}

/// The environment of the preflight of the new agent: its own COOR_HOME,
/// no tool marker of this shell (init can run inside a session of a
/// different tool), and the login folder of the agent in the variable of the
/// tool, so that the usage check reads the login of the agent (#378).
pub(super) fn preflight_env<'a>(
    env: &'a dyn Fn(&str) -> Option<String>,
    login: Option<(&'static str, String)>,
) -> impl Fn(&str) -> Option<String> + 'a {
    let hidden: Vec<String> = Tool::ALL
        .iter()
        .flat_map(|tool| crate::preflight_tool::builtin(*tool).markers)
        .chain(
            [
                "COOR_HOME",
                "COOR_WORKER_URL",
                "COOR_CHANNEL",
                "COOR_AGENT_ID",
            ]
            .map(str::to_string),
        )
        .collect();
    move |key: &str| {
        if let Some((variable, dir)) = &login {
            if key == *variable {
                return Some(dir.clone());
            }
        }
        if hidden.iter().any(|h| h == key) {
            None
        } else {
            env(key)
        }
    }
}

/// Run `coor agent init`. The answer is the exit code.
pub fn run(
    args: &InitArgs,
    env: &dyn Fn(&str) -> Option<String>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    run_with(args, &broker::Hooks::init(), env, stdin, out, diag)
}

/// `coor agent init` with the sign-in hooks of `coor agent new` (#497).
pub(crate) fn run_with(
    args: &InitArgs,
    hooks: &broker::Hooks,
    env: &dyn Fn(&str) -> Option<String>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    let agents = layout::agents_dir(args.agents_dir.as_deref(), env)?;
    let layout = Layout::new(&agents, &args.name)?;
    let old_env = AgentEnv::read(&layout.env_file())?;
    let from_env = |key: &str| {
        old_env
            .as_ref()
            .and_then(|e| e.get(key))
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    let tool = match (args.tool, from_env(keys::TOOL)) {
        (Some(tool), _) => tool,
        (None, Some(name)) => Tool::from_flag(&name)?,
        (None, None) => {
            return Err(CoorError::Usage(
                "give --tool claude|codex|grok|agy for a new agent".into(),
            ))
        }
    };
    let old_config = broker::read_config(&layout.coor_home())?;
    let (worker, channel) = broker::choose(
        (args.worker_url.as_deref(), args.channel.as_ref()),
        old_config.as_ref(),
        env,
    )?;
    let repo_of = |flag: &Option<crate::channel::Channel>, key| match flag {
        Some(repo) => Ok(Some(repo.clone())),
        None => from_env(key)
            .map(|name| crate::channel::Channel::option(key, &name))
            .transpose(),
    };
    let repo = repo_of(&args.repo, keys::REPO)?.unwrap_or_else(|| channel.clone());
    let fork = repo_of(&args.fork, keys::FORK)?;
    let git_base = args
        .git_base
        .clone()
        .map(Ok)
        .or_else(|| from_env(keys::GIT_BASE).map(|base| super::init_args::git_base(&base)))
        .transpose()?
        .unwrap_or_else(|| GITHUB.to_string());
    let clone = layout.clone_dir(&repo)?;
    let remotes = Remotes {
        origin: git::url(&git_base, fork.as_ref().unwrap_or(&repo)),
        upstream: fork.as_ref().map(|_| git::url(&git_base, &repo)),
    };
    let settings = broker::settings(&layout.coor_home(), &worker, &channel)?;
    // A bad old folder and a bad token are refused before init writes anything.
    let carried = args
        .from_cursor
        .as_deref()
        .map(|dir| start::carried(dir, &settings, args.check))
        .transpose()?;
    let new_token = match (args.token_stdin, args.token_file.as_deref()) {
        (true, _) => Some(broker::stdin_token(&settings, stdin)?),
        (false, Some(file)) => Some(super::token_file::file_token(&settings, Path::new(file))?),
        (false, None) => None,
    };

    let mut set = vec![
        (keys::AGENT, args.name.clone()),
        (keys::TOOL, tool.name().to_string()),
        (keys::COOR_HOME, path_text(&layout.coor_home())?),
        (keys::REPO, repo.as_str().to_string()),
        (
            keys::FORK,
            fork.as_ref().map_or("", |f| f.as_str()).to_string(),
        ),
        (keys::GIT_BASE, git_base.clone()),
        (keys::CLONE, path_text(&clone)?),
    ];
    // The user owns the tool folder and the host label. A new tool gets the
    // folder of the new tool: the folder of the old tool is wrong for it.
    let tool_changed = from_env(keys::TOOL).is_some_and(|old| old != tool.name());
    // `--tool-config-dir` (#378) wins; else the user's value stays.
    let config_dir = match &args.tool_config_dir {
        Some(dir) => Some(path_text(&layout::real_path(Path::new(dir))?)?),
        None if tool_changed || from_env(keys::TOOL_CONFIG_DIR).is_none() => {
            Some(tool_config(tool, env)?)
        }
        None => None,
    };
    if let Some(dir) = &config_dir {
        set.push((keys::TOOL_CONFIG_DIR, dir.clone()));
    }
    // The login folder that the preflight checks: the one agent.env will hold.
    let login_dir = config_dir.or_else(|| from_env(keys::TOOL_CONFIG_DIR));
    if from_env(keys::HOST_LABEL).is_none() {
        set.push((keys::HOST_LABEL, host_label(env)));
    }

    let mut report = Report::new(args.check, out);
    ensure_dir(&layout.root, false, &mut report)?;
    ensure_dir(&layout.coor_home(), true, &mut report)?;
    ensure_dir(&layout.inbox(), false, &mut report)?;
    ensure_dir(&layout.runs(), false, &mut report)?;
    broker::ensure(
        &settings,
        &worker,
        &args.name,
        old_config.as_ref(),
        new_token,
        hooks,
        &mut report,
        diag,
    )?;
    start::ensure(&settings, carried.as_ref(), &mut report, diag)?;
    ensure_env(&layout.env_file(), old_env.as_ref(), &set, &mut report)?;
    for change in git::drift(&clone, &remotes)? {
        let what = match change {
            git::Change::Clone => format!("clone {} into {}", remotes.origin, clone.display()),
            git::Change::AddUpstream => format!("add the remote upstream to {}", clone.display()),
        };
        if report.change(what)? {
            git::apply(&clone, &remotes, change)?;
        }
    }

    // MODEL, TOOL_ENV_FILE and FOCUS_FILE (#468): init keeps them and reports them.
    let mut problems = 0;
    let shown = old_env.clone().unwrap_or_default();
    for (line, bad) in super::extras::report(&shown, &layout.root, tool) {
        problems += usize::from(bad);
        writeln!(report.out, "setting: {line}")
            .map_err(|err| CoorError::Io(format!("cannot write the report: {err}")))?;
    }
    let count = report.count;
    let root = layout.root.display();
    // A setting problem is not a change: init does not change these keys.
    let total = if args.check { count + problems } else { count };
    let summary = match (args.check, total) {
        (true, 0) => format!("agent {}: no drift in {root}\n", args.name),
        (true, _) if problems > 0 => format!(
            "agent {}: {count} differences and {} in {root}\n",
            args.name,
            super::soak_report::count(problems, "setting problem")
        ),
        (true, n) => format!("agent {}: {n} differences in {root}\n", args.name),
        (false, 0) => format!("agent {}: nothing to change in {root}\n", args.name),
        (false, n) => format!("agent {}: {n} changes in {root}\n", args.name),
    };
    let flush = |out: &mut dyn Write| {
        out.write_all(summary.as_bytes())
            .and_then(|()| out.flush())
            .map_err(|err| CoorError::Io(format!("cannot write the report: {err}")))
    };
    flush(report.out)?;
    if args.check {
        return Ok(if count + problems == 0 {
            0
        } else {
            EXIT_FAILURE
        });
    }
    // The folder is ready. The preflight line says READY or WAIT and why; a
    // WAIT is a state of this host, not a failure of init.
    let words: Vec<String> = vec![
        "--tool".into(),
        tool.name().into(),
        "--home".into(),
        path_text(&layout.coor_home())?,
    ];
    let login = tool.config_folder().0.zip(login_dir);
    crate::preflight::run(&words, &preflight_env(env, login))?;
    Ok(0)
}
