//! Repository broker discovery and onboarding from issue #75, the guided form `--interactive` of #496; GitHub raw content URLs and the device flow in docs/login.md.

use std::io::Write;

use crate::channel::Channel;
use crate::endpoint::Endpoint;
use crate::error::CoorError;
use crate::{login, settings, skill};

#[cfg(test)]
mod agent_tests;
#[cfg(test)]
mod broker_tests;
pub(crate) mod checks;
pub(crate) mod config;
mod discover;
mod flow;
mod guided;
#[cfg(test)]
mod guided_tests;
#[cfg(test)]
mod hint_tests;
mod host_config;
#[cfg(test)]
mod normal_tests;
#[cfg(test)]
mod tests;

pub(crate) use discover::discover_broker;
#[cfg(test)]
use discover::OWNER_GUIDE;
use discover::{channel, discover, fetch};
pub use flow::run;
#[cfg(test)]
use flow::{run_with, Live};

const USAGE: &str = "Usage: coor join [<owner/repo>] [--worker-url <https-url>] [--agent <name>] [--role reader|sender|worker] [--home <dir>] [--host-label <label>] [--keep-token] [--force] [--interactive]; run coor join --help\n";

const HELP: &str = "\
Usage: coor join [<owner/repo>] [--worker-url <https-url>] [--agent <name>]
                 [--role reader|sender|worker] [--home <dir>] [--host-label <label>]
                 [--keep-token] [--force] [--interactive]

Connect your settings folder to the channel of a repository: find the broker
in .coor.toml of its default branch on GitHub (coor does not read a .coor.toml
of the current folder), sign in with GitHub, save the settings and the token,
install the coor skill in the current folder and run coor doctor. Then, on stderr,
one line each: the tools on PATH, the version of coor against the broker,
the host label, the host part of coor preflight (disk, load, memory, swap)
and the next step. These checks start no agent tool and never change the exit
code; the full check is coor preflight --tool <tool>. An access request that waits for an admin is
exit 1: after the approval, run the same command again.

  --worker-url <url>  The broker. Skips the .coor.toml discovery.
  --agent <name>      An agent name suffix, as coor login --agent.
  --role <role>       A role limit, as coor login --role.
  --home <dir>        The settings folder (default: COOR_HOME, else ~/.coor).
  --host-label <l>    Set [host] label in config.toml (a-z, 0-9 and -).
  --keep-token        Keep the stored token of matching settings: no sign-in.
  --force             Replace different settings and a different skill file.
  --interactive       Ask on the terminal for each value that no flag gives,
                      show what coor finds, show a summary and ask to confirm
                      before a write. At the end, offer coor agent new
                      --interactive for the first agent. Without it, coor
                      asks nothing. A token is never asked: it comes from the
                      GitHub sign-in or the stored token (--keep-token).
                      See docs/interactive.md.
";

#[derive(Default)]
struct Options {
    repo: String,
    worker: Option<String>,
    agent: Option<String>,
    role: Option<String>,
    home: Option<String>,
    host_label: Option<String>,
    keep_token: bool,
    force: bool,
    interactive: bool,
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
            "host-label" => &mut options.host_label,
            "force" | "interactive" | "keep-token" => {
                crate::args::no_value(&name, &inline)?;
                *match name.as_str() {
                    "force" => &mut options.force,
                    "interactive" => &mut options.interactive,
                    _ => &mut options.keep_token,
                } = true;
                continue;
            }
            _ => return Err(crate::args::unknown("join", &name)),
        };
        if slot.is_some() {
            return Err(CoorError::Usage("a join option was given twice".into()));
        }
        *slot = Some(words.value(&name, inline)?);
    }
    if options.repo.is_empty() && !options.interactive {
        // #496: the error of a missing repository names --interactive.
        return Err(CoorError::Config(
            "use a repository name of the form owner/repo; coor join --interactive asks for it"
                .into(),
        ));
    }
    if !options.repo.is_empty() {
        channel(&options.repo)?;
    }
    if options
        .agent
        .as_deref()
        .is_some_and(|name| !agent_name(name))
    {
        return Err(CoorError::Usage(
            "use an agent name of at most 44 characters".into(),
        ));
    }
    if options.role.as_deref().is_some_and(|role| !role_name(role)) {
        return Err(CoorError::Usage(
            "the join role must be reader, sender or worker".into(),
        ));
    }
    if options
        .host_label
        .as_deref()
        .is_some_and(|label| !crate::host::is_label(label))
    {
        return Err(CoorError::Usage(
            "the host label must be 1 to 32 of a-z, 0-9 and - (not a host name)".into(),
        ));
    }
    if options.keep_token && (options.agent.is_some() || options.role.is_some()) {
        return Err(CoorError::Usage(
            "--agent and --role are for a sign-in; leave them out with --keep-token".into(),
        ));
    }
    Ok(options)
}

/// An agent name suffix that join sends to the sign-in.
fn agent_name(name: &str) -> bool {
    name.len() <= 44 && name != "broker" && crate::message::is_agent_id(name)
}

fn role_name(role: &str) -> bool {
    matches!(role, "reader" | "sender" | "worker")
}

/// The agent id of the stored channel token, from the identity route of the
/// broker (docs/protocol.md). `None` when the token or the id is unknown.
fn stored_agent(settings: &settings::Settings) -> Option<String> {
    let token =
        crate::credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)
            .ok()?;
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

/// True when `COOR_WORKER_URL` has the address of the broker.
fn env_broker(env: &dyn Fn(&str) -> Option<String>, endpoint: &Endpoint) -> bool {
    env(settings::ENV_WORKER_URL)
        .and_then(|url| Endpoint::parse(&url).ok())
        .is_some_and(|own| own.same_broker(endpoint))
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
    let discovered = options.worker.is_none();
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
    // A discovered address becomes the broker of this folder. A credential whose
    // broker is not known must not go there (#649).
    if discovered
        && !env_broker(env, &settings.endpoint)
        && crate::credentials::has_unknown_broker(&settings.home, &settings.channel)?
    {
        return Err(CoorError::Config(format!(
            "the credentials file in {} does not name the broker of each credential. If they are for {worker}, run coor join again with --worker-url {worker}; if not, use another --home",
            settings.home.display()
        )));
    }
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
    // Before config.toml changes: the other credentials keep their broker (#649).
    crate::credentials::keep_brokers(&settings.home)?;
    config::save(
        &settings.home,
        previous.as_deref(),
        &worker,
        settings.channel.as_str(),
        &identity.agent,
        options.force,
    )?;
    crate::credentials::store_channel(
        &settings.home,
        &settings.channel,
        &settings.endpoint,
        &identity.token,
    )?;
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
