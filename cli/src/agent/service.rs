//! `coor agent service install|check|remove` of NeoTech/agent-swarm#331: keep `coor agent run` running as a systemd user unit or a launchd agent; behaviour from the decision record docs/decisions/331-agent-service.md.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::{CoorError, EXIT_FAILURE};
use crate::preflight_tool::Tool;
use crate::tool_session;

use super::env_file::{self as keys, AgentEnv};
use super::layout::{self, Layout};
use super::service_args::{Action, ServiceArgs};
use super::service_ctl::{Manager, Runner, SystemRunner};
use super::service_unit::{self, Kind, Spec};

/// The facts of the host that the service text uses.
pub struct Host {
    pub kind: Kind,
    pub home: PathBuf,
    /// The folder of the unit files or the plists.
    pub unit_dir: PathBuf,
    /// The coor program that the service runs (a real path).
    pub coor: PathBuf,
    /// The PATH of the caller: only to find the folder of the tool.
    pub path: Option<String>,
}

fn io<'a>(what: &'a str, path: &'a Path) -> impl FnOnce(std::io::Error) -> CoorError + 'a {
    move |err| CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
}

fn say(out: &mut dyn Write, line: &str) -> Result<(), CoorError> {
    writeln!(out, "{line}").map_err(|err| CoorError::Io(format!("cannot write the report: {err}")))
}

/// Run `coor agent service`. The answer is the exit code.
pub fn run(
    args: &ServiceArgs,
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> Result<u8, CoorError> {
    let kind = Kind::host()?;
    let home = layout::user_home(env)?;
    let coor = std::env::current_exe()
        .map_err(|err| CoorError::Io(format!("cannot find the coor program: {err}")))?;
    let host = Host {
        kind,
        unit_dir: kind.unit_dir(&home, env("XDG_CONFIG_HOME").as_deref()),
        home,
        coor: coor_program(&coor, env("PATH").as_deref())?,
        path: env("PATH"),
    };
    let agents = layout::agents_dir(args.agents_dir.as_deref(), env)?;
    run_on(args, &host, &agents, &mut SystemRunner, out)
}

/// The coor program of the unit: the `coor` on PATH when it is the running
/// program (a package link such as /opt/homebrew/bin/coor stays valid after
/// an upgrade), else the running program as an absolute path.
fn coor_program(exe: &Path, path: Option<&str>) -> Result<PathBuf, CoorError> {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    let on_path = tool_session::find_program("coor", path)
        .filter(|found| found.is_absolute() && real(found).is_some() && real(found) == real(exe));
    match on_path {
        Some(found) => Ok(found),
        None => layout::real_path(exe),
    }
}

/// `coor agent service` on `host` with the programs of `runner`.
pub fn run_on(
    args: &ServiceArgs,
    host: &Host,
    agents: &Path,
    runner: &mut dyn Runner,
    out: &mut dyn Write,
) -> Result<u8, CoorError> {
    let names = match &args.name {
        Some(name) => vec![name.clone()],
        None => all_names(host, agents, args.action != Action::Install)?,
    };
    if names.is_empty() {
        say(
            out,
            &format!("no agent folders with an agent.env in {}", agents.display()),
        )?;
        return Ok(0);
    }
    if args.dry_run {
        for name in &names {
            let file = host.unit_dir.join(host.kind.file_name(name));
            say(
                out,
                &format!("# {} (dry run: nothing is written)", file.display()),
            )?;
            let (text, warning) = expected(host, agents, name)?;
            if let Some(warning) = warning {
                say(out, &format!("# warning: {warning}"))?;
            }
            out.write_all(text.as_bytes())
                .map_err(|err| CoorError::Io(format!("cannot write the unit: {err}")))?;
        }
        return Ok(0);
    }
    let mut manager = Manager::connect(host.kind, runner)?;
    let mut drift = 0;
    let mut failed = 0;
    for name in &names {
        let result = match args.action {
            Action::Install => install(host, agents, name, &mut manager, out).map(|()| 0),
            Action::Check => check(host, agents, name, &mut manager, out),
            Action::Remove => remove(host, name, &mut manager, out).map(|()| 0),
        };
        match result {
            Ok(count) => drift += count,
            // With --all a broken agent does not stop the others.
            Err(err) if args.name.is_none() => {
                say(out, &format!("error: agent {name}: {err}"))?;
                failed += 1;
            }
            Err(err) => return Err(err),
        }
    }
    if args.action != Action::Remove {
        if let Some(note) = manager.linger_note() {
            say(out, &format!("note: {note}"))?;
        }
    }
    if failed > 0 {
        say(out, &format!("{failed} of {} agents failed", names.len()))?;
    }
    Ok(if drift == 0 && failed == 0 {
        0
    } else {
        EXIT_FAILURE
    })
}

/// The agent names: each folder in `agents` with an agent.env; with
/// `installed` also each coor agent unit in the unit folder (check and
/// remove find a unit whose agent folder is gone).
fn all_names(host: &Host, agents: &Path, installed: bool) -> Result<Vec<String>, CoorError> {
    let mut names = Vec::new();
    let mut add = |dir: &Path, name_of: &dyn Fn(&std::fs::DirEntry) -> Option<String>| {
        let entries = match std::fs::read_dir(dir) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            other => other.map_err(io("read", dir))?,
        };
        for entry in entries {
            let entry = entry.map_err(io("read", dir))?;
            if let Some(name) = name_of(&entry) {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        Ok::<(), CoorError>(())
    };
    add(agents, &|entry| {
        let name = entry.file_name().into_string().ok()?;
        layout::check_name(&name).ok()?;
        entry
            .path()
            .join(layout::ENV_FILE)
            .is_file()
            .then_some(name)
    })?;
    if installed {
        add(&host.unit_dir, &|entry| {
            host.kind
                .name_of_file(&entry.file_name().into_string().ok()?)
        })?;
    }
    names.sort();
    Ok(names)
}

/// The text of the unit of `name`, and a warning about the tool.
pub fn expected(
    host: &Host,
    agents: &Path,
    name: &str,
) -> Result<(String, Option<String>), CoorError> {
    let layout = Layout::new(agents, name)?;
    let agent_env = AgentEnv::read(&layout.env_file())?.ok_or_else(|| {
        CoorError::Config(format!(
            "{} does not exist: run coor agent init {name} first",
            layout.env_file().display()
        ))
    })?;
    let tool = Tool::from_flag(agent_env.get(keys::TOOL).unwrap_or(""))?;
    let tool_dir = tool_session::find_program(tool.name(), host.path.as_deref())
        .and_then(|program| program.parent().map(Path::to_path_buf));
    let warning = tool_dir.is_none().then(|| {
        format!(
            "the program {} is not on the PATH of this shell: the service PATH takes the folder of the tool from it, \
             and the loop refuses to start without the tool; put it on PATH and run install again",
            tool.name()
        )
    });
    let spec = Spec {
        name: name.to_string(),
        coor: host.coor.clone(),
        agents: agents.to_path_buf(),
        path: service_unit::service_path(host.kind, &host.coor, tool_dir.as_deref(), &host.home),
        root: layout.root,
    };
    Ok((service_unit::render(host.kind, &spec)?, warning))
}

/// The text of a file, None when it does not exist.
fn read_text(path: &Path) -> Result<Option<String>, CoorError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(io("read", path)(err)),
    }
}

/// Write `text` to `path` through a new file and a rename (mode 644).
fn write_text(path: &Path, text: &str) -> Result<(), CoorError> {
    let dir = path
        .parent()
        .ok_or_else(|| CoorError::Io(format!("{} has no folder", path.display())))?;
    std::fs::create_dir_all(dir).map_err(io("make", dir))?;
    let tmp = dir.join(format!(
        ".{}.coor-new",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("unit")
    ));
    std::fs::write(&tmp, text).map_err(io("write", &tmp))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644))
            .map_err(io("set the mode of", &tmp))?;
    }
    std::fs::rename(&tmp, path).map_err(io("write", path))
}

/// The first line number where two texts differ.
fn first_difference(a: &str, b: &str) -> usize {
    let (mut left, mut right) = (a.lines(), b.lines());
    let mut line = 1;
    loop {
        match (left.next(), right.next()) {
            (None, None) => return line,
            (x, y) if x == y => line += 1,
            _ => return line,
        }
    }
}

fn install(
    host: &Host,
    agents: &Path,
    name: &str,
    manager: &mut Manager,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let (text, warning) = expected(host, agents, name)?;
    // A unit without the tool folder fails at each start: write nothing.
    if let Some(why) = warning {
        return Err(CoorError::Config(why));
    }
    let file = host.unit_dir.join(host.kind.file_name(name));
    let changed = read_text(&file)?.as_deref() != Some(text.as_str());
    let mut done = Vec::new();
    if changed {
        write_text(&file, &text)?;
        manager.reload()?;
        done.push(format!("write {}", file.display()));
    }
    done.extend(manager.start(name, &file, changed)?);
    for action in &done {
        say(out, &format!("install: {action}"))?;
    }
    let log = Layout::new(agents, name)?.root.join(service_unit::LOG_FILE);
    let summary = if done.is_empty() {
        format!(
            "agent {name}: service {} has nothing to change",
            host.kind.unit(name)
        )
    } else {
        format!(
            "agent {name}: service {} installed; log {}",
            host.kind.unit(name),
            log.display()
        )
    };
    say(out, &summary)
}

/// Report each difference to install. The answer is their count.
fn check(
    host: &Host,
    agents: &Path,
    name: &str,
    manager: &mut Manager,
    out: &mut dyn Write,
) -> Result<usize, CoorError> {
    let unit = host.kind.unit(name);
    let file = host.unit_dir.join(host.kind.file_name(name));
    let mut drift = Vec::new();
    let env_file = Layout::new(agents, name)?.env_file();
    if !env_file.is_file() && file.exists() {
        say(
            out,
            &format!(
                "drift: {} has no agent ({} does not exist): run coor agent service remove {name}",
                file.display(),
                env_file.display()
            ),
        )?;
        return Ok(1);
    }
    let (text, warning) = expected(host, agents, name)?;
    if let Some(warning) = warning {
        say(out, &format!("warning: {warning}"))?;
    }
    match read_text(&file)? {
        None => drift.push(format!("{} does not exist", file.display())),
        Some(found) if found != text => drift.push(format!(
            "{} differs from the text of install (first at line {})",
            file.display(),
            first_difference(&found, &text)
        )),
        Some(_) => {}
    }
    let state = manager.state(name)?;
    if !state.enabled {
        let word = match host.kind {
            Kind::Systemd => "enabled",
            Kind::Launchd => "loaded",
        };
        drift.push(format!("{unit} is not {word}"));
    }
    if !state.running {
        drift.push(format!("{unit} does not run (state: {})", state.detail));
    }
    for line in &drift {
        say(out, &format!("drift: {line}"))?;
    }
    let summary = if drift.is_empty() {
        format!(
            "agent {name}: service {unit} runs (state: {}); no drift",
            state.detail
        )
    } else {
        format!(
            "agent {name}: {} differences in service {unit}",
            drift.len()
        )
    };
    say(out, &summary)?;
    Ok(drift.len())
}

fn remove(
    host: &Host,
    name: &str,
    manager: &mut Manager,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let unit = host.kind.unit(name);
    let file = host.unit_dir.join(host.kind.file_name(name));
    let mut done = Vec::new();
    if manager.stop(name)? {
        done.push(format!("stop {unit} (the running session ends)"));
    }
    match std::fs::remove_file(&file) {
        Ok(()) => {
            manager.reload()?;
            done.push(format!("delete {}", file.display()));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(io("delete", &file)(err)),
    }
    for action in &done {
        say(out, &format!("remove: {action}"))?;
    }
    say(
        out,
        &if done.is_empty() {
            format!("agent {name}: no service {unit} to remove")
        } else {
            format!("agent {name}: service {unit} removed; the agent folder stays")
        },
    )
}

// The tests run on Unix only (see the file); Windows is refused (below).
#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;

#[cfg(all(test, windows))]
#[test]
fn the_service_is_refused_on_windows() {
    assert!(matches!(Kind::host(), Err(CoorError::Usage(_))));
}
