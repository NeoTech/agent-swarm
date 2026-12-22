//! Settings from ~/.coor/config.toml with flag and environment overrides; layout from NeoTech/agent-swarm#11 (Research 3/7), TOML v1.0 syntax.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::channel::Channel;
use crate::endpoint::Endpoint;
use crate::error::CoorError;
use crate::message;

/// The file with `worker_url`, `channel`, `agent_id` and `groups`.
pub const CONFIG_FILE: &str = "config.toml";
/// Environment variable for the settings folder.
pub const ENV_HOME: &str = "COOR_HOME";
/// Environment variable for the Worker address.
pub const ENV_WORKER_URL: &str = "COOR_WORKER_URL";
/// Environment variable for the channel.
pub const ENV_CHANNEL: &str = "COOR_CHANNEL";
/// Environment variable for the agent id.
pub const ENV_AGENT_ID: &str = "COOR_AGENT_ID";

/// Values from the command line. Each one overrides the environment, and the environment overrides the file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overrides {
    pub home: Option<String>,
    pub worker_url: Option<String>,
    pub channel: Option<String>,
    pub agent_id: Option<String>,
}

/// The resolved settings of one command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The settings folder (`~/.coor`).
    pub home: PathBuf,
    pub endpoint: Endpoint,
    pub channel: Channel,
    /// The agent id. `coor monitor` uses it to select messages.
    pub agent_id: Option<String>,
    /// The groups of this agent (`group:<name>` addresses).
    pub groups: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConfigFile {
    pub(crate) worker_url: Option<String>,
    pub(crate) channel: Option<String>,
    channels: Option<Vec<String>>,
    /// `[wrap]` (#446): read by `coor wrap`, a build feature.
    #[cfg_attr(not(feature = "wrap"), allow(dead_code))]
    pub(crate) wrap: Option<toml::Table>,
    agent_id: Option<String>,
    #[serde(default)]
    groups: Vec<String>,
    /// Tables and keys that other commands read, listed so that the file stays valid: `preflight` (#265, #286), `host` (#364), `model` (#355), `watch` (#387), `remote_update` (#274), `pinned_version` (#532), `repo_prune` (#530).
    #[allow(dead_code)]
    preflight: Option<toml::Table>,
    #[allow(dead_code)]
    host: Option<toml::Table>,
    #[allow(dead_code)]
    model: Option<toml::Table>,
    #[allow(dead_code)]
    watch: Option<toml::Table>,
    #[allow(dead_code)]
    remote_update: Option<bool>,
    #[allow(dead_code)]
    pinned_version: Option<String>,
    pub(crate) repo_prune: Option<toml::Table>,
}

/// A settings folder that starts with `~/` (or `~` alone) is in the home
/// folder, also when the shell did not expand it: in a quoted `--home`, in
/// `COOR_HOME` and in an answer of `--interactive`. Other `~` forms are refused.
pub fn expand_home(dir: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let Some(rest) = dir.strip_prefix('~') else {
        return Ok(dir.to_string());
    };
    let rest = match rest.strip_prefix('/') {
        Some(rest) => rest,
        None if rest.is_empty() => "",
        None if cfg!(windows) && rest.starts_with('\\') => &rest[1..],
        None => {
            return Err(CoorError::Usage(
                "coor expands only ~/ in the settings folder; give the full path".into(),
            ))
        }
    };
    let user = env("HOME")
        .filter(|d| !d.is_empty())
        .or_else(|| env("USERPROFILE").filter(|d| !d.is_empty()))
        .ok_or_else(|| {
            CoorError::Config(
                "no HOME to expand ~ in the settings folder; give the full path".into(),
            )
        })?;
    let path = Path::new(&user).join(rest);
    Ok(path.to_string_lossy().into_owned())
}

/// Find the settings folder: `--home`, then `COOR_HOME`, then `~/.coor` (`%USERPROFILE%\.coor` on Windows).
pub fn home_dir(
    flags: &Overrides,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf, CoorError> {
    let chosen = flags.home.clone().or_else(|| env(ENV_HOME));
    if let Some(dir) = chosen.filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(expand_home(&dir, env)?));
    }
    let user = env("HOME")
        .filter(|d| !d.is_empty())
        .or_else(|| env("USERPROFILE").filter(|d| !d.is_empty()));
    match user {
        Some(dir) => Ok(PathBuf::from(dir).join(".coor")),
        None => Err(CoorError::Config(format!(
            "cannot find the home folder; set {ENV_HOME} or use --home"
        ))),
    }
}

pub(crate) fn read_config(path: &Path) -> Result<ConfigFile, CoorError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(ConfigFile::default()),
        Err(err) => {
            return Err(CoorError::Config(format!(
                "cannot read {}: {err}",
                path.display()
            )))
        }
    };
    toml::from_str(&text).map_err(|err| {
        CoorError::Config(format!(
            "{} is not valid: {}",
            path.display(),
            err.message()
        ))
    })
}

/// Load the settings. `env` reads one environment variable, so that a test can give its own values.
pub fn load(
    flags: &Overrides,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Settings, CoorError> {
    let home = home_dir(flags, env)?;
    let file = read_config(&home.join(CONFIG_FILE))?;
    let channel = choose_channel(flags, env, file.channel.as_deref());
    resolve(home, flags, env, file, channel.as_deref())
}

/// The agent id alone, for a read-only command that needs no channel or
/// broker address: `--agent-id`, then `COOR_AGENT_ID`, then `agent_id` of
/// the config file. No home folder gives the flag or environment value.
pub fn agent_id_only(
    flags: &Overrides,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<String>, CoorError> {
    let from_file = match home_dir(flags, env) {
        Ok(home) => read_config(&home.join(CONFIG_FILE))?.agent_id,
        Err(_) => None,
    };
    Ok(flags
        .agent_id
        .clone()
        .or_else(|| env(ENV_AGENT_ID))
        .or(from_file)
        .map(|v| v.trim().to_string())
        .filter(|v| message::is_agent_id(v)))
}

/// Resolve monitor channels in flag, environment, or file order.
pub fn load_monitors(
    flags: &Overrides,
    channels: &[String],
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<Settings>, CoorError> {
    let home = home_dir(flags, env)?;
    let mut file = read_config(&home.join(CONFIG_FILE))?;
    let names = if !channels.is_empty() {
        channels.to_vec()
    } else if let Some(channel) = choose_channel(flags, env, None) {
        return resolve(home, flags, env, file, Some(&channel)).map(|settings| vec![settings]);
    } else if let Some(channels) = file.channels.take() {
        channels
    } else {
        let channel = file.channel.clone();
        return resolve(home, flags, env, file, channel.as_deref()).map(|settings| vec![settings]);
    };
    let (channel, rest) = names.split_first().ok_or_else(|| {
        CoorError::Config("the channels list must have at least one channel".into())
    })?;
    let first = resolve(home, flags, env, file, Some(channel))?;
    let mut seen = HashSet::from([first.channel.key()]);
    let mut settings = vec![first.clone()];
    for name in rest {
        let channel = parse_channel(name)?;
        if !seen.insert(channel.key()) {
            return Err(CoorError::Config(format!(
                "repeated channel {}",
                channel.as_str()
            )));
        }
        settings.push(Settings {
            channel,
            ..first.clone()
        });
    }
    Ok(settings)
}

fn choose_channel(
    flags: &Overrides,
    env: &dyn Fn(&str) -> Option<String>,
    file: Option<&str>,
) -> Option<String> {
    flags
        .channel
        .clone()
        .or_else(|| env(ENV_CHANNEL))
        .or_else(|| file.map(str::to_owned))
}

fn parse_channel(name: &str) -> Result<Channel, CoorError> {
    Channel::parse(name).map_err(|err| CoorError::Config(format!("bad channel: {err}")))
}

fn missing(home: &Path, key: &str, var: &str, flag: &str) -> CoorError {
    CoorError::Config(format!(
        "no {key}: set it in {}, in {var} or with {flag}",
        home.join(CONFIG_FILE).display()
    ))
}

fn resolve(
    home: PathBuf,
    flags: &Overrides,
    env: &dyn Fn(&str) -> Option<String>,
    file: ConfigFile,
    channel: Option<&str>,
) -> Result<Settings, CoorError> {
    let path = home.join(CONFIG_FILE);
    let pick = |flag: &Option<String>, var: &str, from_file: Option<String>| {
        flag.clone()
            .or_else(|| env(var))
            .or(from_file)
            .filter(|v| !v.trim().is_empty())
    };
    let worker_url = pick(&flags.worker_url, ENV_WORKER_URL, file.worker_url)
        .ok_or_else(|| missing(&home, "worker_url", ENV_WORKER_URL, "--worker-url"))?;
    let agent_id = pick(&flags.agent_id, ENV_AGENT_ID, file.agent_id);
    if let Some(id) = &agent_id {
        if !message::is_agent_id(id) {
            return Err(CoorError::Config(
                "bad agent_id: use 1-64 characters of a-z 0-9 . _ - and start with a letter or a digit; 'all' is the address of each agent and is not permitted".into(),
            ));
        }
    }
    for group in &file.groups {
        if !message::is_group_name(group) {
            return Err(CoorError::Config(format!(
                "bad group name in {}: use a-z 0-9 - and start with a letter",
                path.display()
            )));
        }
    }
    let endpoint = Endpoint::parse(&worker_url)?;
    let name = channel
        .filter(|name| !name.trim().is_empty())
        .ok_or_else(|| missing(&home, "channel", ENV_CHANNEL, "--channel"))?;
    let channel = parse_channel(name)?;
    Ok(Settings {
        home,
        endpoint,
        channel,
        agent_id,
        groups: file.groups,
    })
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
