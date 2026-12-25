//! The broker settings and the token of an agent COOR_HOME (NeoTech/agent-swarm#329): config.toml, and the token from stdin or the `coor login` device flow; identity route of docs/protocol.md.

use std::io::{Read, Write};
use std::path::Path;

use crate::channel::Channel;
use crate::credentials::{self, Token};
use crate::endpoint::Endpoint;
use crate::error::CoorError;
use crate::settings::{self, Settings, CONFIG_FILE};

use super::config_file::write_config;
use super::init::Report;

/// The broker part of config.toml of the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentConfig {
    pub worker_url: String,
    pub channel: Channel,
    pub agent_id: Option<String>,
}

/// Read `<coor home>/config.toml`. `Ok(None)` when it does not exist.
pub fn read_config(home: &Path) -> Result<Option<AgentConfig>, CoorError> {
    let path = home.join(CONFIG_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(CoorError::Config(format!(
                "cannot read {}: {err}",
                path.display()
            )))
        }
    };
    let bad = || CoorError::Config(format!("{} is not valid", path.display()));
    let value: toml::Table = toml::from_str(&text).map_err(|_| bad())?;
    let text_of = |key: &str| value.get(key).and_then(toml::Value::as_str);
    let worker_url = text_of("worker_url").ok_or_else(bad)?.to_string();
    let channel = Channel::parse(text_of("channel").ok_or_else(bad)?).map_err(|_| bad())?;
    let agent_id = text_of("agent_id").map(str::to_string);
    Ok(Some(AgentConfig {
        worker_url,
        channel,
        agent_id,
    }))
}

/// The broker of the agent: the flags, then the config.toml of the agent,
/// then your own coor settings. A flag that differs from the agent config is
/// refused: init does not move an agent to a different broker.
pub fn choose(
    flags: (Option<&str>, Option<&Channel>),
    old: Option<&AgentConfig>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<(String, Channel), CoorError> {
    if let Some(old) = old {
        let worker_differs = flags.0.is_some_and(|w| w != old.worker_url);
        let channel_differs = flags.1.is_some_and(|c| c.key() != old.channel.key());
        if worker_differs || channel_differs {
            return Err(CoorError::Config(
                "the config.toml of the agent has a different broker; edit it or use a new agent name"
                    .into(),
            ));
        }
        return Ok((old.worker_url.clone(), old.channel.clone()));
    }
    let overrides = settings::Overrides {
        worker_url: flags.0.map(str::to_string),
        channel: flags.1.map(|c| c.as_str().to_string()),
        ..Default::default()
    };
    let source = settings::load(&overrides, env).map_err(|err| {
        CoorError::Config(format!(
            "no broker for the new agent ({err}); run coor join first, or give --worker-url and --channel"
        ))
    })?;
    let worker = match flags.0 {
        Some(worker) => worker.to_string(),
        None => env(settings::ENV_WORKER_URL)
            .filter(|w| !w.is_empty())
            .or(settings::read_config(&source.home.join(CONFIG_FILE))?.worker_url)
            .ok_or_else(|| {
                CoorError::Config("no worker_url in your coor settings; give --worker-url".into())
            })?,
    };
    Ok((worker, source.channel))
}

/// A token that init got in this run.
pub(crate) enum NewToken {
    /// From stdin, checked with the identity route. Not tracked: the admin
    /// that issued it owns it.
    Stdin { agent: String, token: Token },
    /// From the device flow. Its drop revokes it if no file holds it.
    Login(crate::login::Identity),
}

impl NewToken {
    fn agent(&self) -> &str {
        match self {
            NewToken::Stdin { agent, .. } => agent,
            NewToken::Login(identity) => &identity.agent,
        }
    }

    fn token(&self) -> &Token {
        match self {
            NewToken::Stdin { token, .. } => token,
            NewToken::Login(identity) => &identity.token,
        }
    }
}

/// Read one token line from `input` and check it with the broker. A bad
/// token is refused here, before init writes a file. No error shows the token.
pub(crate) fn stdin_token(
    settings: &Settings,
    input: &mut dyn Read,
) -> Result<NewToken, CoorError> {
    let mut bytes = Vec::new();
    input
        .take(8 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|err| CoorError::Io(format!("cannot read stdin: {}", err.kind())))?;
    let refused = |why: &str| CoorError::Usage(format!("the token on stdin is refused: {why}"));
    let text = String::from_utf8(bytes).map_err(|_| refused("it is not UTF-8"))?;
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let line = lines.next().ok_or_else(|| refused("stdin is empty"))?;
    if lines.next().is_some() {
        return Err(refused("give one line"));
    }
    let token = Token::new(line.trim())
        .ok_or_else(|| refused("use 1 to 4096 visible ASCII characters, no space"))?;
    checked_token(settings, token, "on stdin")
}

/// Ask the broker who the token is. `source` names the origin in an error.
pub(super) fn checked_token(
    settings: &Settings,
    token: Token,
    source: &str,
) -> Result<NewToken, CoorError> {
    let client = crate::http::Client::new(&settings.endpoint, &settings.channel, &token);
    let identity = client.get_json("identity").map_err(|err| match err {
        CoorError::Refused { status, .. } => CoorError::Config(format!(
            "the broker refused the token {source} (HTTP {status}); init wrote nothing"
        )),
        // Keep the kind of the error, so that the text has one prefix.
        CoorError::Transport(m) => CoorError::Transport(token.scrub(&m)),
        CoorError::BrokerUnreachable(m) => CoorError::BrokerUnreachable(token.scrub(&m)),
        CoorError::Protocol(m) => CoorError::Protocol(token.scrub(&m)),
        other => CoorError::Transport(token.scrub(&other.to_string())),
    })?;
    let agent = identity["agent"]
        .as_str()
        .filter(|agent| crate::message::is_agent_id(agent))
        .ok_or_else(|| CoorError::Protocol("the identity answer has no agent id".into()))?;
    Ok(NewToken::Stdin {
        agent: agent.to_string(),
        token,
    })
}

/// The stored token of the channel, `None` when the file has none.
fn stored(settings: &Settings) -> Result<Option<Token>, CoorError> {
    match std::fs::symlink_metadata(settings.home.join(credentials::CREDENTIALS_FILE)) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(CoorError::Io(format!("cannot read credentials: {err}"))),
        Ok(meta) if !meta.is_file() => {
            return Err(CoorError::Config(
                "coor/credentials must be a regular file".into(),
            ))
        }
        Ok(_) => {}
    }
    // A folder with only the admin secret has no agent token yet.
    if credentials::has_only_admin_secret(&settings.home) {
        return Ok(None);
    }
    match credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint) {
        Ok(token) => Ok(Some(token)),
        Err(CoorError::Config(why)) if why.contains("no valid token") => Ok(None),
        Err(err) => Err(err),
    }
}

/// Set the credentials file to mode 600 when other users can open it. True
/// when `--check` found a mode to change: the token cannot be read then.
fn credentials_mode(home: &Path, report: &mut Report) -> Result<bool, CoorError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = home.join(credentials::CREDENTIALS_FILE);
        if let Ok(meta) = std::fs::symlink_metadata(&path) {
            let mode = meta.permissions().mode() & 0o777;
            if meta.is_file() && mode & 0o077 != 0 {
                let what = format!("set the mode of {} from {mode:o} to 600", path.display());
                if !report.change(what)? {
                    return Ok(true);
                }
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(
                    |err| {
                        CoorError::Io(format!(
                            "cannot change the mode of {}: {err}",
                            path.display()
                        ))
                    },
                )?;
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (home, &report);
    Ok(false)
}

/// The sign-in function of `coor login` and `coor join` (`login::sign_in`); a test gives a fake.
pub(crate) type SignIn<'a> = &'a dyn Fn(
    &Settings,
    Option<String>,
    Option<String>,
    Option<Token>,
    &mut dyn Write,
) -> Result<crate::login::Identity, CoorError>;

/// A check of a new token before a write: the settings, the token and its agent id.
pub(crate) type Gate<'a> = &'a dyn Fn(&Settings, &Token, &str) -> Result<(), CoorError>;

/// How [`ensure`] gets and checks a new token (#497).
pub(crate) struct Hooks<'a> {
    /// The `--role` of the GitHub sign-in (`coor join --role`). None: the default of the broker.
    pub role: Option<String>,
    pub sign_in: SignIn<'a>,
    /// An error of the gate stops before each write. The drop of a sign-in
    /// token then revokes it (#254).
    pub gate: Gate<'a>,
}

fn no_gate(_: &Settings, _: &Token, _: &str) -> Result<(), CoorError> {
    Ok(())
}

impl Hooks<'static> {
    /// The hooks of `coor agent init`: the sign-in of `coor login`, no role and no gate.
    pub(crate) fn init() -> Hooks<'static> {
        Hooks {
            role: None,
            sign_in: &crate::login::sign_in,
            gate: &no_gate,
        }
    }
}

/// Make config.toml and the token match. `new` is the token of `--token-stdin`.
/// Without it, a missing token starts the device flow of `coor login`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ensure(
    settings: &Settings,
    worker: &str,
    name: &str,
    old: Option<&AgentConfig>,
    new: Option<NewToken>,
    hooks: &Hooks,
    report: &mut Report,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    if credentials_mode(&settings.home, report)? {
        return Ok(());
    }
    let current = stored(settings)?;
    let new = match new {
        Some(new) if current.as_ref() == Some(new.token()) => {
            // The same token again: nothing to change.
            Some(new).filter(|new| old.and_then(|o| o.agent_id.as_deref()) != Some(new.agent()))
        }
        Some(new) => Some(new),
        None if current.is_some() => None,
        None if report.check => {
            report.change("store the agent token in coor/credentials".into())?;
            None
        }
        None => Some(NewToken::Login((hooks.sign_in)(
            settings,
            Some(name.to_string()),
            hooks.role.clone(),
            None,
            diag,
        )?)),
    };
    if let Some(new) = &new {
        (hooks.gate)(settings, new.token(), new.agent())?;
    }
    let agent = match (&new, &current, old.and_then(|o| o.agent_id.clone())) {
        (Some(new), _, _) => Some(new.agent().to_string()),
        (None, _, Some(agent)) => Some(agent),
        (None, Some(token), None) if !report.check => Some(identity_of(settings, token)?),
        _ => None,
    };
    let want = AgentConfig {
        worker_url: worker.to_string(),
        channel: settings.channel.clone(),
        agent_id: agent,
    };
    let config_differs = match old {
        None => true,
        Some(old) => old.agent_id != want.agent_id || old.agent_id.is_none(),
    };
    if config_differs
        && report.change(format!(
            "write {}",
            settings.home.join(CONFIG_FILE).display()
        ))?
    {
        write_config(&settings.home, &want)?;
    }
    if let Some(new) = new {
        if report.change("store the agent token in coor/credentials".into())? {
            credentials::store_channel(
                &settings.home,
                &settings.channel,
                &settings.endpoint,
                new.token(),
            )?;
            if current.is_some() {
                // A failed diagnostic must not stop init after the write.
                let _ = writeln!(
                    diag,
                    "coor agent init: the replaced token stays valid until it expires; revoke it with 'coor token revoke' if no agent uses it"
                );
            }
        }
    }
    Ok(())
}

/// The agent id of a stored token, from the identity route.
fn identity_of(settings: &Settings, token: &Token) -> Result<String, CoorError> {
    let answer = crate::http::Client::new(&settings.endpoint, &settings.channel, token)
        .get_json("identity")?;
    answer["agent"]
        .as_str()
        .filter(|agent| crate::message::is_agent_id(agent))
        .map(str::to_string)
        .ok_or_else(|| CoorError::Protocol("the identity answer has no agent id".into()))
}

/// The settings of the agent COOR_HOME for this broker.
pub fn settings(home: &Path, worker: &str, channel: &Channel) -> Result<Settings, CoorError> {
    Ok(Settings {
        home: home.to_path_buf(),
        endpoint: Endpoint::parse(worker)?,
        channel: channel.clone(),
        agent_id: None,
        groups: Vec::new(),
    })
}
