//! `coor agent new --mode wrap` (NeoTech/agent-swarm#497): the folder of a wrapped agent with the steps of `coor agent init` (folders, token, config.toml, message position, clone) plus `[wrap]`, the skill and start.sh; `[wrap]` keys of docs/wrap.md.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::channel::Channel;
use crate::error::CoorError;
use crate::preflight_tool::Tool;

use super::broker::{self, AgentConfig, Hooks};
use super::config_file::{self, WrapWant};
use super::env_file::AgentEnv;
use super::init::{ensure_dir, Report};
use super::layout::{self, path_text, Layout};
use super::new_args::NewArgs;
use super::steps::{self, CloneSpec};
use super::wrap_files::{self as files, WRAP_ENV};

/// What a wrapped agent needs before a write: from the flags, then wrap.env.
pub(super) struct Plan {
    pub layout: Layout,
    pub old: Option<AgentEnv>,
    pub home: PathBuf,
    pub tool: Option<Tool>,
    pub tool_args: Vec<String>,
}

/// Read the folder and the flags. Nothing is written.
pub(super) fn plan(
    args: &NewArgs,
    layout: Layout,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Plan, CoorError> {
    let old = AgentEnv::read(&layout.root.join(WRAP_ENV))?;
    let from_env = |key: &str| steps::saved(old.as_ref(), key);
    let home = match args.home.clone().or_else(|| from_env(files::COOR_HOME)) {
        Some(dir) => {
            let expanded = crate::settings::expand_home(&dir, env)?;
            layout::real_path(Path::new(&expanded))?
        }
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
) -> Result<(Option<CloneSpec>, PathBuf), CoorError> {
    let from_env = |key: &str| steps::saved(plan.old.as_ref(), key);
    let old_work = from_env(files::WORK_DIR).filter(|_| from_env(files::REPO).is_none());
    if let Some(dir) = args
        .workdir
        .clone()
        .or(old_work.filter(|_| args.repo.is_none()))
    {
        return Ok((None, layout::real_path(Path::new(&dir))?));
    }
    let flags = (
        args.repo.as_ref(),
        args.fork.as_ref(),
        args.git_base.as_ref(),
    );
    let spec = CloneSpec::of(flags, plan.old.as_ref(), channel)?;
    let dir = plan.layout.clone_dir(&spec.repo)?;
    Ok((Some(spec), dir))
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
    let carried = steps::carried(args.from_cursor.as_deref(), &settings, args.check)?;
    let tokens = (args.token_stdin, args.token_file.as_deref());
    let new_token = steps::new_token(tokens, &settings, stdin)?;
    let mut set = vec![
        (files::AGENT, args.name.clone()),
        (files::TOOL, tool.name().to_string()),
        (files::COOR_HOME, path_text(&plan.home)?),
        (files::WORK_DIR, path_text(&work)?),
    ];
    if let Some(spec) = &clone {
        set.extend(spec.keys());
    }
    let remotes = clone.as_ref().map(CloneSpec::remotes);
    super::pace_config::precheck(&plan.home, tool, &args.pace)?;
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
        Ok(_) => None,
        Err(err) => match crate::access::waiting(&err) {
            Some(text) => Some(text.to_string()),
            None => return Err(err),
        },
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
    super::pace_config::ensure(&plan.home, tool, &args.pace, &mut report)?;
    // wrap.env marks the mode, also while an access request waits: a run
    // with only the name then continues.
    files::ensure_file(&layout.root.join(WRAP_ENV), &env_text, 0o600, &mut report)?;
    if let Some(message) = waits {
        return Ok(Done::Waits(message));
    }
    super::start::ensure(&settings, carried.as_ref(), &mut report, diag)?;
    if let Some(remotes) = &remotes {
        steps::ensure_clone(&work, remotes, &mut report)?;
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
    report.line(&steps::summary(
        &args.name,
        &layout.root,
        args.check,
        count,
        0,
    ))?;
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
/// and codex, #521) or `[wrap.tool.<name>]` of config.toml.
pub(super) fn has_profile(home: &Path, tool: Tool) -> bool {
    matches!(tool, Tool::Claude | Tool::Codex)
        || wrap_table(home)
            .is_some_and(|wrap| wrap.get("tool").and_then(|t| t.get(tool.name())).is_some())
}

/// coor wrap starts the tool with the deny policy (#522): it knows the rule
/// format of the tool (wrap/deny), `[wrap.deny]` names it in `unguarded`, or the
/// policy has no rule. The same rules as `wrap::deny::prepare`; a bad table is false.
#[cfg(feature = "wrap")]
pub(super) fn can_guard(home: &Path, tool: Tool) -> bool {
    if matches!(tool, Tool::Claude | Tool::Codex) {
        return true;
    }
    let config = match wrap_table(home).and_then(|wrap| wrap.get("deny").cloned()) {
        Some(table) => match crate::wrap::deny::parse(&table) {
            Ok(config) => config,
            Err(_) => return false,
        },
        None => crate::wrap::deny::DenyConfig::default(),
    };
    config.policy().is_empty() || config.unguarded.iter().any(|name| name == tool.name())
}

/// A build with no `wrap` feature has no `coor wrap`, so no deny rule stops a start.
#[cfg(not(feature = "wrap"))]
pub(super) fn can_guard(_home: &Path, _tool: Tool) -> bool {
    true
}

/// The `[wrap]` table of config.toml.
fn wrap_table(home: &Path) -> Option<toml::Value> {
    let text = config_file::read_text(home).ok().flatten()?;
    toml::from_str::<toml::Table>(&text).ok()?.remove("wrap")
}

#[cfg(all(test, feature = "wrap"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// `can_guard` gives the answer of `coor wrap` for grok and each `[wrap.deny]` (#522).
    #[test]
    fn can_guard_follows_the_start_rule_of_coor_wrap() {
        let home = std::env::temp_dir().join(format!("coor-can-guard-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let file = home.join(crate::settings::CONFIG_FILE);
        for (text, want) in [
            ("", false),
            ("[wrap.deny]\nunguarded = [\"grok\"]\n", true),
            // No rule: coor wrap starts the tool with the deny policy none.
            ("[wrap.deny]\nbaseline = false\n", true),
            (
                "[wrap.deny]\nbaseline = false\ncommands = [\"npm publish\"]\n",
                false,
            ),
            // coor wrap refuses a bad table.
            ("[wrap.deny]\nbaseline = false\nbasline = 1\n", false),
        ] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(can_guard(&home, Tool::Grok), want, "{text}");
            assert!(can_guard(&home, Tool::Codex), "{text}");
        }
        std::fs::remove_dir_all(&home).unwrap();
    }

    /// `has_profile` gives the built-in profiles of coor wrap (#521).
    #[test]
    fn has_profile_follows_the_built_in_profiles_of_coor_wrap() {
        let home = std::env::temp_dir().join(format!("coor-has-profile-{}", std::process::id()));
        for tool in [Tool::Claude, Tool::Codex, Tool::Grok, Tool::Agy] {
            let built_in = crate::wrap::screen::Profile::built_in(tool.name()).is_some();
            assert_eq!(has_profile(&home, tool), built_in, "{}", tool.name());
        }
        assert!(has_profile(&home, Tool::Codex));
    }
}
