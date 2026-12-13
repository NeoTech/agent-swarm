//! The broker discovery of `coor join` from issue #75 and #337: the `.coor.toml` of a repository at its GitHub raw content URL (docs/install.md).

use serde::Deserialize;

use crate::channel::{Channel, ChannelError};
use crate::endpoint::Endpoint;
use crate::error::CoorError;

use super::Options;

pub(super) fn channel(name: &str) -> Result<Channel, CoorError> {
    Channel::parse(name).map_err(|err| match err {
        // The name is not echoed: it holds a token form.
        ChannelError::HoldsToken => CoorError::Usage(err.to_string()),
        _ => CoorError::Config("use a repository name of the form owner/repo".into()),
    })
}

/// The owner checklist in docs/install.md that a discovery error links to (#337).
pub(crate) const OWNER_GUIDE: &str =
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

pub(super) fn fetch(url: &str) -> Result<Option<String>, CoorError> {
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

pub(super) fn discover(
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
