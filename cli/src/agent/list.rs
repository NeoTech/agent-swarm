//! `coor agent list` (NeoTech/agent-swarm#497): the agent folders under the agents folder, read from their files only (agent.env, wrap.env, config.toml, the service unit file and the cursor lock of std::fs::File::try_lock).

use std::io::Write;
use std::path::Path;

use serde_json::{json, Value};

use crate::args::{no_value, unknown, Word, Words};
use crate::error::CoorError;

use super::env_file::{self as keys, AgentEnv};
use super::layout::{self, Layout};
use super::new_args::Mode;
use super::wrap_files::{self as files, WRAP_ENV};

pub const LIST_USAGE: &str = "\
Usage: coor agent list [--json] [--agents-dir <dir>]

List the agents in ~/agents (or --agents-dir): the name, the mode (wrap or
headless), the tool, the agent id, the folder, and what the files show:
'service' when a unit file of coor agent service is there (headless), and
'running' when a process holds the message position of its COOR_HOME (coor
agent run, coor wrap or coor monitor). coor reads no process list.
";

/// The parsed options.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ListArgs {
    pub help: bool,
    pub json: bool,
    pub agents_dir: Option<String>,
}

pub fn parse_list(words: &[String]) -> Result<ListArgs, CoorError> {
    let mut args = ListArgs::default();
    let mut words = Words::new(words);
    while let Some(word) = words.next() {
        let Word::Option(name, inline) = word else {
            return Err(CoorError::Usage("coor agent list takes no name".into()));
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                args.help = true;
            }
            "json" => {
                no_value(&name, &inline)?;
                args.json = true;
            }
            "agents-dir" if args.agents_dir.is_none() => {
                args.agents_dir = Some(words.value(&name, inline)?);
            }
            _ => return Err(unknown("agent list", &name)),
        }
    }
    Ok(args)
}

/// True when a process holds the cursor lock of the channel in `home`;
/// `None` when no lock file is there.
fn running(home: &Path, channel: &crate::channel::Channel) -> Option<bool> {
    let path = home.join(crate::cursor::lock_file_name(channel));
    let file = std::fs::OpenOptions::new().write(true).open(path).ok()?;
    match file.try_lock() {
        Ok(()) => {
            let _ = file.unlock();
            Some(false)
        }
        Err(std::fs::TryLockError::WouldBlock) => Some(true),
        Err(std::fs::TryLockError::Error(_)) => None,
    }
}

/// One agent folder as a JSON object, or `None` for a folder of no agent.
fn entry(layout: &Layout, unit_file: Option<&Path>) -> Result<Option<Value>, CoorError> {
    let (mode, env) = match super::new::folder_mode(layout) {
        Some(Mode::Headless) => (Mode::Headless, AgentEnv::read(&layout.env_file())?),
        Some(Mode::Wrap) => (Mode::Wrap, AgentEnv::read(&layout.root.join(WRAP_ENV))?),
        None => return Ok(None),
    };
    let env = env.unwrap_or_default();
    let home = env
        .get(keys::COOR_HOME)
        .filter(|h| !h.is_empty())
        .map_or_else(|| layout.coor_home(), std::path::PathBuf::from);
    // A bad config.toml does not stop the list: the row shows no id.
    let config = super::broker::read_config(&home).ok().flatten();
    let work = match mode {
        Mode::Headless => env.get(keys::CLONE),
        Mode::Wrap => env.get(files::WORK_DIR),
    };
    Ok(Some(json!({
        "name": layout.name,
        "mode": mode.name(),
        "tool": env.get(keys::TOOL),
        "agent_id": config.as_ref().and_then(|c| c.agent_id.clone()),
        "channel": config.as_ref().map(|c| c.channel.as_str().to_string()),
        "folder": layout.root.display().to_string(),
        "coor_home": home.display().to_string(),
        "work_dir": work,
        "service": unit_file.is_some_and(Path::is_file),
        "running": config.as_ref().and_then(|c| running(&home, &c.channel)).unwrap_or(false),
    })))
}

/// The unit file of an agent on this host, `None` with no service manager.
fn unit_file(name: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<std::path::PathBuf> {
    let kind = super::service_unit::Kind::host().ok()?;
    let home = layout::user_home(env).ok()?;
    Some(
        kind.unit_dir(&home, env("XDG_CONFIG_HOME").as_deref())
            .join(kind.file_name(name)),
    )
}

/// The agent names in `agents`, sorted.
fn names(agents: &Path) -> Result<Vec<String>, CoorError> {
    let mut names: Vec<String> = match std::fs::read_dir(agents) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| layout::check_name(name).is_ok())
            .collect(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(err) => {
            return Err(CoorError::Io(format!(
                "cannot read {}: {err}",
                agents.display()
            )))
        }
    };
    names.sort();
    Ok(names)
}

/// The local agents whose config.toml has the agent id `agent` on the
/// channel `channel` (#497). The same id on a different channel is a
/// different agent (#500). Channel names compare by their key: GitHub names
/// are case-insensitive.
pub(super) fn holders(
    agents: &Path,
    channel: &crate::channel::Channel,
    agent: &str,
) -> Result<Vec<String>, CoorError> {
    let mut found = Vec::new();
    for name in names(agents)? {
        // A folder that coor cannot read holds no id here; agent list shows it.
        let row = Layout::new(agents, &name).and_then(|layout| entry(&layout, None));
        if let Ok(Some(row)) = row {
            let same_channel = row["channel"]
                .as_str()
                .and_then(|c| crate::channel::Channel::parse(c).ok())
                .is_some_and(|c| c.key() == channel.key());
            if same_channel && row["agent_id"].as_str() == Some(agent) {
                found.push(name);
            }
        }
    }
    Ok(found)
}

/// Run `coor agent list`.
pub fn run(
    args: &ListArgs,
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> Result<u8, CoorError> {
    let agents = layout::agents_dir(args.agents_dir.as_deref(), env)?;
    let mut rows = Vec::new();
    for name in names(&agents)? {
        let layout = Layout::new(&agents, &name)?;
        if let Some(row) = entry(&layout, unit_file(&name, env).as_deref())? {
            rows.push(row);
        }
    }
    let text = if args.json {
        format!("{}\n", Value::Array(rows))
    } else if rows.is_empty() {
        format!("No agents in {}.\n", agents.display())
    } else {
        table(&rows)
    };
    out.write_all(text.as_bytes())
        .map_err(|err| CoorError::Io(format!("cannot write the list: {err}")))?;
    Ok(0)
}

fn table(rows: &[Value]) -> String {
    let cell = |row: &Value, key: &str| match &row[key] {
        Value::String(text) => text.clone(),
        Value::Bool(true) => "yes".into(),
        Value::Bool(false) => "no".into(),
        _ => "-".into(),
    };
    let heads = [
        "NAME", "MODE", "TOOL", "AGENT_ID", "SERVICE", "RUNNING", "FOLDER",
    ];
    let fields = [
        "name", "mode", "tool", "agent_id", "service", "running", "folder",
    ];
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|row| fields.iter().map(|f| cell(row, f)).collect())
        .collect();
    let width: Vec<usize> = (0..heads.len())
        .map(|i| {
            cells
                .iter()
                .map(|c| c[i].chars().count())
                .fold(heads[i].len(), usize::max)
        })
        .collect();
    let line = |parts: Vec<&str>| {
        let mut text = String::new();
        for (i, part) in parts.iter().enumerate() {
            if i + 1 == parts.len() {
                text.push_str(part);
            } else {
                text.push_str(&format!("{part:<w$}  ", w = width[i]));
            }
        }
        text.push('\n');
        text
    };
    let mut text = line(heads.to_vec());
    for row in &cells {
        text.push_str(&line(row.iter().map(String::as_str).collect()));
    }
    text
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_options_are_parsed() {
        let words = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let args = parse_list(&words(&["--json", "--agents-dir", "/a"])).unwrap();
        assert!(args.json && args.agents_dir.as_deref() == Some("/a"));
        for bad in [
            &["x"][..],
            &["--frob"],
            &["--json=1"],
            &["--agents-dir", "a", "--agents-dir", "b"],
        ] {
            assert!(parse_list(&words(bad)).is_err(), "{bad:?}");
        }
    }
}
