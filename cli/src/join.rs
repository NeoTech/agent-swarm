//! Repository broker discovery and onboarding from issue #75; GitHub raw content URLs and the device flow in docs/login.md.

use std::io::Write;

use serde::Deserialize;

use crate::channel::{Channel, ChannelError};
use crate::endpoint::Endpoint;
use crate::error::CoorError;
use crate::{doctor, login, settings, skill};

#[cfg(test)]
mod agent_tests;
pub(crate) mod config;
#[cfg(test)]
mod hint_tests;
#[cfg(test)]
mod tests;

const USAGE: &str = "Usage: coor join <owner/repo> [--worker-url <https-url>] [--agent <name>] [--role reader|sender|worker] [--home <dir>] [--force]\n";

#[derive(Default)]
struct Options {
    repo: String,
    worker: Option<String>,
    agent: Option<String>,
    role: Option<String>,
    home: Option<String>,
    force: bool,
}

fn parse(words: &[String]) -> Result<Options, CoorError> {
    let mut options = Options::default();
    let mut words = crate::args::Words::new(words);
    while let Some(word) = words.next() {
        let crate::args::Word::Option(name, inline) = word else {
            if let crate::args::Word::Plain(repo) = word {
                if !options.repo.is_empty() {
                    return Err(CoorError::Usage(USAGE.trim().into()));
                }
                options.repo = repo;
            }
            continue;
        };
        let slot = match name.as_str() {
            "worker-url" => &mut options.worker,
            "agent" => &mut options.agent,
            "role" => &mut options.role,
            "home" => &mut options.home,
            "force" => {
                crate::args::no_value(&name, &inline)?;
                options.force = true;
                continue;
            }
            _ => return Err(crate::args::unknown("join", &name)),
        };
        if slot.is_some() {
            return Err(CoorError::Usage("a join option was given twice".into()));
        }
        *slot = Some(words.value(&name, inline)?);
    }
    channel(&options.repo)?;
    if options.agent.as_deref().is_some_and(|name| {
        name.len() > 44 || name == "broker" || !crate::message::is_agent_id(name)
    }) {
        return Err(CoorError::Usage(
            "use an agent name of at most 44 characters".into(),
        ));
    }
    if options
        .role
        .as_deref()
        .is_some_and(|role| !matches!(role, "reader" | "sender" | "worker"))
    {
        return Err(CoorError::Usage(
            "the join role must be reader, sender or worker".into(),
        ));
    }
    Ok(options)
}

fn channel(name: &str) -> Result<Channel, CoorError> {
    Channel::parse(name).map_err(|err| match err {
        // The name is not echoed: it holds a token form.
        ChannelError::HoldsToken => CoorError::Usage(err.to_string()),
        _ => CoorError::Config("use a repository name of the form owner/repo".into()),
    })
}

/// The owner checklist in docs/install.md that a discovery error links to (#337).
const OWNER_GUIDE: &str =
    "https://github.com/NeoTech/agent-swarm/blob/main/docs/install.md#owner-checklist";

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Discovery {
    worker_url: Option<String>,
    channel: Option<String>,
}

/// The discovery error for a repository without a usable `.coor.toml`: the
/// problem, the `--worker-url` way, and what to ask the owner (#337). Only
/// the problem changes, so the text fits the one-line limit of the error
/// display (`error::one_line`). The link comes last: no punctuation follows it.
fn owner_hint(problem: &str) -> String {
    format!(
        "{problem}. With a broker URL from the owner, run \
         coor join <owner/repo> --worker-url <https-url>. If not, ask the owner \
         to add .coor.toml and enable GitHub sign-in: {OWNER_GUIDE}"
    )
}

fn fetch_failed() -> CoorError {
    CoorError::Transport(owner_hint("cannot read .coor.toml"))
}

fn fetch(url: &str) -> Result<Option<String>, CoorError> {
    let mut answer = crate::http::agent()
        .get(url)
        .call()
        .map_err(|_| fetch_failed())?;
    match answer.status().as_u16() {
        404 => Ok(None),
        200 => answer
            .body_mut()
            .with_config()
            .limit(16_384)
            .read_to_string()
            .map(Some)
            .map_err(|_| fetch_failed()),
        _ => Err(fetch_failed()),
    }
}

/// The broker of a repository from its `.coor.toml`, as `coor join` finds it (#497).
pub(crate) fn discover_broker(repo: &str) -> Result<(String, Channel), CoorError> {
    let options = Options {
        repo: repo.to_string(),
        ..Options::default()
    };
    discover(&options, fetch)
}

fn discover(
    options: &Options,
    get: impl FnOnce(&str) -> Result<Option<String>, CoorError>,
) -> Result<(String, Channel), CoorError> {
    // An explicit address avoids GitHub discovery, including for private repositories.
    let file = if options.worker.is_some() {
        Discovery::default()
    } else {
        // The repository name goes through the channel rule and the one
        // checked URL builder before any request (#247).
        let repo = channel(&options.repo)?;
        let url = crate::url_check::checked_url(format!(
            "https://raw.githubusercontent.com/{}/HEAD/.coor.toml",
            repo.as_str()
        ))?;
        let text = get(&url)?.ok_or_else(|| {
            CoorError::Config(owner_hint(
                // GitHub gives 404 also for a private repository or a wrong name.
                "no public .coor.toml in this repository, so no coor broker yet",
            ))
        })?;
        toml::from_str(&text)
            .map_err(|_| CoorError::Config(owner_hint(".coor.toml is not valid")))?
    };
    let worker = options
        .worker
        .clone()
        .or(file.worker_url)
        .ok_or_else(|| CoorError::Config(owner_hint(".coor.toml has no worker_url")))?;
    let endpoint = Endpoint::parse(&worker)?;
    if !endpoint.tls() {
        return Err(CoorError::Config(
            "join requires an HTTPS broker; use --worker-url <https-url>".into(),
        ));
    }
    let target = channel(file.channel.as_deref().unwrap_or(&options.repo))?;
    Ok((worker, target))
}

/// Connect a collaborator, save settings, install the project skill, and check the broker.
pub fn run(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    diag: &mut dyn Write,
) -> Result<String, CoorError> {
    if words == ["--help"] || words == ["-h"] {
        return Ok(USAGE.into());
    }
    let options = parse(words)?;
    let found = discover(&options, fetch)?;
    onboard(
        options,
        found,
        env,
        diag,
        login::sign_in,
        |args, env, diag| {
            doctor::run(args, env, diag)?;
            Ok(crate::notes::after_join(args, env, diag))
        },
        stored_agent,
    )
}

/// The agent id of the stored channel token, from the identity route of the
/// broker (docs/protocol.md). `None` when the token or the id is unknown.
fn stored_agent(settings: &settings::Settings) -> Option<String> {
    let token = crate::credentials::load_channel(&settings.home, &settings.channel).ok()?;
    let identity = crate::http::Client::new(&settings.endpoint, &settings.channel, &token)
        .get_json("identity")
        .ok()?;
    identity["agent"]
        .as_str()
        .filter(|agent| crate::message::is_agent_id(agent))
        .map(str::to_owned)
}

/// The settings options that join gives to doctor and to the notes read
/// (#338). A test of `notes::after_join` uses the same function.
pub(crate) fn check_args(
    home: &std::path::Path,
    worker: String,
    channel: &str,
    agent: &str,
) -> Vec<String> {
    vec![
        "--home".into(),
        home.to_string_lossy().into_owned(),
        "--worker-url".into(),
        worker,
        "--channel".into(),
        channel.into(),
        "--agent-id".into(),
        agent.into(),
    ]
}

fn onboard(
    options: Options,
    (worker, target): (String, Channel),
    env: &dyn Fn(&str) -> Option<String>,
    diag: &mut dyn Write,
    sign_in: impl FnOnce(
        &settings::Settings,
        Option<String>,
        Option<String>,
        Option<crate::credentials::Token>,
        &mut dyn Write,
    ) -> Result<login::Identity, CoorError>,
    check: impl FnOnce(
        &[String],
        &dyn Fn(&str) -> Option<String>,
        &mut dyn Write,
    ) -> Result<String, CoorError>,
    stored_agent: impl FnOnce(&settings::Settings) -> Option<String>,
) -> Result<String, CoorError> {
    let home = settings::home_dir(
        &settings::Overrides {
            home: options.home,
            ..Default::default()
        },
        env,
    )?;
    let settings = settings::Settings {
        home,
        endpoint: Endpoint::parse(&worker)?,
        channel: target,
        agent_id: None,
        groups: vec![],
    };
    let previous = config::read(&settings.home)?;
    config::check(
        previous.as_deref(),
        &worker,
        settings.channel.as_str(),
        options.force,
    )?;
    let identity = sign_in(&settings, options.agent, options.role, None, diag)?;
    let old = config::old_agent(previous.as_deref());
    if let Some(old) = old
        .as_deref()
        .filter(|old| !options.force && *old != identity.agent)
    {
        // A changed id keeps the account of the stored channel token, or needs
        // --force. The refusal comes before each write (#243).
        if !config::same_account(&identity.agent, stored_agent(&settings).as_deref()) {
            return Err(config::agent_conflict(old, &identity.agent));
        }
    }
    config::save(
        &settings.home,
        previous.as_deref(),
        &worker,
        settings.channel.as_str(),
        &identity.agent,
        options.force,
    )?;
    crate::credentials::store_channel(&settings.home, &settings.channel, &identity.token)?;
    if let Some(old) = old.filter(|old| *old != identity.agent) {
        // A failed write to stderr must not stop the join after the files are written.
        let _ = writeln!(
            diag,
            "coor join: agent_id {old} in config.toml becomes {}, the id of the new token",
            identity.agent
        );
    }
    skill::install(std::path::Path::new(skill::DEFAULT_FOLDER), options.force)?;
    let args = check_args(
        &settings.home,
        worker,
        settings.channel.as_str(),
        &identity.agent,
    );
    // The check gives the channel notes (#338): they follow the connected line.
    let notes = check(&args, env, diag)?;
    Ok(format!(
        "Connected to {} as {} ({}). Agents: run coor monitor.\n{notes}",
        settings.channel.as_str(),
        identity.agent,
        identity.role
    ))
}
