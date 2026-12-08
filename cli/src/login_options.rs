//! Login options for the GitHub OAuth device flow; docs/console.md and GitHub OAuth documentation.
use crate::error::CoorError;
use crate::settings::Overrides;

pub(crate) const USAGE: &str = "Usage: coor login --channel <owner/repo> [--agent <name>] [--role reader|sender|worker] [--console] [--refresh] [--private-repo] [--worker-url <url>] [--home <dir>]\n";

/// The `--help` text: the usage line and what `--refresh` does (#381).
pub(crate) const HELP: &str = concat!(
    "Usage: coor login --channel <owner/repo> [--agent <name>] [--role reader|sender|worker] [--console] [--refresh] [--private-repo] [--worker-url <url>] [--home <dir>]\n",
    "\n",
    "--refresh keeps the agent and the role of the saved credential.\n",
    "With --console it renews the GitHub sign-in of the saved console session with its\n",
    "stored refresh token. It signs in again (a new code; the new session replaces the\n",
    "old one) only when that renewal is refused or not possible.\n",
    "Without --console it signs in again and issues a new agent token.\n",
);

#[derive(Default)]
pub(crate) struct Options {
    pub settings: Overrides,
    pub agent: Option<String>,
    pub role: Option<String>,
    pub refresh: bool,
    pub private_repo: bool,
}

pub(crate) fn parse(words: &[String]) -> Result<Options, CoorError> {
    let mut options = Options::default();
    let mut args = words.iter();
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--channel" => &mut options.settings.channel,
            "--worker-url" => &mut options.settings.worker_url,
            "--home" => &mut options.settings.home,
            "--agent" => &mut options.agent,
            "--role" => &mut options.role,
            "--console" if options.role.is_none() => {
                options.role = Some("console".into());
                continue;
            }
            "--private-repo" if !options.private_repo => {
                options.private_repo = true;
                continue;
            }
            "--refresh" if !options.refresh => {
                options.refresh = true;
                continue;
            }
            _ => return Err(CoorError::Usage(USAGE.trim_end().into())),
        };
        if slot.is_some() {
            return Err(CoorError::Usage("a login option was given twice".into()));
        }
        let value = args
            .next()
            .filter(|arg| !arg.is_empty() && !arg.starts_with("--"))
            .ok_or_else(|| CoorError::Usage("a login option needs a value".into()))?;
        if flag == "--channel" {
            crate::channel::Channel::option("channel", value)?;
        }
        *slot = Some(value.clone());
    }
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
        .is_some_and(|role| !matches!(role, "reader" | "sender" | "worker" | "console"))
    {
        return Err(CoorError::Usage(
            "the login role must be reader, sender or worker".into(),
        ));
    }
    if options.refresh
        && (options.agent.is_some()
            || options
                .role
                .as_deref()
                .is_some_and(|role| role != "console"))
    {
        return Err(CoorError::Usage(
            "refresh keeps the existing agent and role limit".into(),
        ));
    }
    Ok(options)
}
