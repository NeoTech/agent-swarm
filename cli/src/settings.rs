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
    /// Tables and keys that other commands read, listed so that the file stays valid: `preflight` (#265, #286), `host` (#364), `model` (#355), `watch` (#387), `remote_update` (#274).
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
}

/// Find the settings folder: `--home`, then `COOR_HOME`, then `~/.coor` (`%USERPROFILE%\.coor` on Windows).
pub fn home_dir(
    flags: &Overrides,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf, CoorError> {
    let chosen = flags.home.clone().or_else(|| env(ENV_HOME));
    if let Some(dir) = chosen.filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir));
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
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn temp_home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("coor-settings-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |key: &str| map.get(key).cloned()
    }

    const FILE: &str = "worker_url = \"https://file.example.dev\"\nchannel = \"file/repo\"\nagent_id = \"file-agent\"\ngroups = [\"worker\"]\n";

    #[test]
    fn reads_the_file() {
        let home = temp_home("file");
        std::fs::write(home.join(CONFIG_FILE), FILE).unwrap();
        let env = env_of(&[(ENV_HOME, home.to_str().unwrap())]);
        let s = load(&Overrides::default(), &env).unwrap();
        assert_eq!(s.channel.as_str(), "file/repo");
        assert_eq!(s.agent_id.as_deref(), Some("file-agent"));
        assert_eq!(s.groups, vec!["worker".to_string()]);
        assert_eq!(s.endpoint.host(), "file.example.dev");
    }

    #[test]
    fn environment_overrides_file_and_flag_overrides_environment() {
        let home = temp_home("override");
        std::fs::write(home.join(CONFIG_FILE), FILE).unwrap();
        let env = env_of(&[
            (ENV_HOME, home.to_str().unwrap()),
            (ENV_CHANNEL, "env/repo"),
            (ENV_AGENT_ID, "env-agent"),
            (ENV_WORKER_URL, "https://env.example.dev"),
        ]);
        let s = load(&Overrides::default(), &env).unwrap();
        assert_eq!(s.channel.as_str(), "env/repo");
        assert_eq!(s.agent_id.as_deref(), Some("env-agent"));
        assert_eq!(s.endpoint.host(), "env.example.dev");
        let flags = Overrides {
            channel: Some("flag/repo".into()),
            agent_id: Some("flag-agent".into()),
            worker_url: Some("https://flag.example.dev".into()),
            home: None,
        };
        let s = load(&flags, &env).unwrap();
        assert_eq!(s.channel.as_str(), "flag/repo");
        assert_eq!(s.agent_id.as_deref(), Some("flag-agent"));
        assert_eq!(s.endpoint.host(), "flag.example.dev");
    }

    #[test]
    fn monitor_channel_selection_keeps_writes_single_channel() {
        let home = temp_home("multi");
        std::fs::write(
            home.join(CONFIG_FILE),
            format!("{FILE}channels = [\"one/repo\", \"two/repo\"]\n"),
        )
        .unwrap();
        let flags = Overrides::default();
        let file = env_of(&[(ENV_HOME, home.to_str().unwrap())]);
        let names: Vec<_> = load_monitors(&flags, &[], &file)
            .unwrap()
            .into_iter()
            .map(|settings| settings.channel.as_str().to_owned())
            .collect();
        assert_eq!(names, ["one/repo", "two/repo"]);
        assert_eq!(load(&flags, &file).unwrap().channel.as_str(), "file/repo");
        let env = env_of(&[
            (ENV_HOME, home.to_str().unwrap()),
            (ENV_CHANNEL, "env/repo"),
        ]);
        assert_eq!(
            load_monitors(&flags, &[], &env).unwrap()[0]
                .channel
                .as_str(),
            "env/repo"
        );
        let explicit = load_monitors(&flags, &["flag/repo".into()], &env).unwrap();
        assert_eq!(explicit.len(), 1);
        assert_eq!(explicit[0].channel.as_str(), "flag/repo");
        let duplicate =
            load_monitors(&flags, &["one/repo".into(), "ONE/REPO".into()], &env).unwrap_err();
        assert!(duplicate.to_string().contains("repeated channel"));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn home_comes_from_flag_then_env_then_user_folder() {
        let env = env_of(&[(ENV_HOME, "/env/home"), ("HOME", "/users/a")]);
        let flags = Overrides {
            home: Some("/flag/home".into()),
            ..Overrides::default()
        };
        assert_eq!(home_dir(&flags, &env).unwrap(), PathBuf::from("/flag/home"));
        assert_eq!(
            home_dir(&Overrides::default(), &env).unwrap(),
            PathBuf::from("/env/home")
        );
        let env = env_of(&[("HOME", "/users/a")]);
        assert_eq!(
            home_dir(&Overrides::default(), &env).unwrap(),
            PathBuf::from("/users/a").join(".coor")
        );
        let env = env_of(&[("USERPROFILE", "C:\\Users\\a")]);
        assert!(home_dir(&Overrides::default(), &env)
            .unwrap()
            .ends_with(".coor"));
        assert!(home_dir(&Overrides::default(), &env_of(&[])).is_err());
    }

    #[test]
    fn missing_and_bad_values_are_config_errors() {
        let home = temp_home("missing");
        let env = env_of(&[(ENV_HOME, home.to_str().unwrap())]);
        let err = load(&Overrides::default(), &env).unwrap_err();
        assert!(err.to_string().contains("no worker_url"), "{err}");
        std::fs::write(home.join(CONFIG_FILE), "worker_url = \"https://a.dev\"\n").unwrap();
        let err = load(&Overrides::default(), &env).unwrap_err();
        assert!(err.to_string().contains("no channel"), "{err}");
        std::fs::write(home.join(CONFIG_FILE), "worker_url = [1\n").unwrap();
        assert_eq!(
            load(&Overrides::default(), &env).unwrap_err().exit_code(),
            2
        );
        std::fs::write(home.join(CONFIG_FILE), "wrker_url = \"https://a.dev\"\n").unwrap();
        assert!(load(&Overrides::default(), &env).is_err());
        std::fs::write(
            home.join(CONFIG_FILE),
            "worker_url = \"https://a.dev\"\nchannel = \"nochannel\"\n",
        )
        .unwrap();
        assert!(load(&Overrides::default(), &env)
            .unwrap_err()
            .to_string()
            .contains("bad channel"));
        std::fs::write(
            home.join(CONFIG_FILE),
            "worker_url = \"https://a.dev\"\nchannel = \"a/b\"\nagent_id = \"Bad Id\"\n",
        )
        .unwrap();
        assert!(load(&Overrides::default(), &env)
            .unwrap_err()
            .to_string()
            .contains("bad agent_id"));
        // `all` is the address of each agent. It cannot be the id of one.
        let flags = Overrides {
            worker_url: Some("https://a.dev".into()),
            channel: Some("a/b".into()),
            agent_id: Some("all".into()),
            home: None,
        };
        let err = load(&flags, &env_of(&[(ENV_HOME, home.to_str().unwrap())])).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(
            err.to_string()
                .contains("'all' is the address of each agent"),
            "{err}"
        );
    }
}
