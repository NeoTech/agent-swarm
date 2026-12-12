//! The latest release tag (issue #454): the redirect of github.com/<repo>/releases/latest first, the GitHub REST API "Get the latest release" second, with its rate limit headers (docs.github.com, "Rate limits for the REST API"); RFC 9110 sections 10.2.2 (Location) and 15.4 (3xx).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::CoorError;
use crate::release::check_tag;

const REPOSITORY: &str = "NeoTech/agent-swarm";

/// The two places that name the latest release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sources {
    /// The release page. It answers with a redirect to `.../releases/tag/<tag>`.
    /// GitHub does not count it in the API rate limit.
    pub web: String,
    /// The REST API route. It has a rate limit for each IP address (60 requests
    /// each hour without a token). Only the second source.
    pub api: String,
}

impl Sources {
    pub fn github() -> Result<Self, CoorError> {
        Ok(Self {
            web: crate::url_check::checked_url(format!(
                "https://github.com/{REPOSITORY}/releases/latest"
            ))?,
            api: crate::url_check::checked_url(format!(
                "https://api.github.com/repos/{REPOSITORY}/releases/latest"
            ))?,
        })
    }
}

/// The parts of one HTTP answer that the release lookup reads.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub location: Option<String>,
    /// `x-ratelimit-remaining`.
    pub remaining: Option<String>,
    /// `x-ratelimit-reset`: UTC seconds since the epoch.
    pub reset: Option<String>,
    /// `retry-after`: seconds.
    pub retry_after: Option<String>,
    pub body: String,
}

/// The latest release tag from GitHub. Diagnostics go to `diag`.
pub fn latest(diag: &mut dyn std::io::Write) -> Result<String, CoorError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    latest_from(&Sources::github()?, &fetch, now, diag)
}

/// `latest` with the sources, the request and the clock as parameters, so that
/// a test can replay recorded answers.
pub fn latest_from(
    sources: &Sources,
    fetch: &dyn Fn(&str) -> Result<Answer, CoorError>,
    now: u64,
    diag: &mut dyn std::io::Write,
) -> Result<String, CoorError> {
    match fetch(&sources.web) {
        Ok(answer) => {
            if let Some(tag) = tag_from_redirect(sources, &answer) {
                return Ok(tag);
            }
            note(
                diag,
                &format!(
                    "the release page gave no release tag (HTTP {}); asking the GitHub API",
                    answer.status
                ),
            )?;
        }
        Err(error) => note(
            diag,
            &format!("cannot read the release page ({error}); asking the GitHub API"),
        )?,
    }
    let answer = fetch(&sources.api).map_err(|error| {
        CoorError::Transport(format!(
            "cannot read the latest GitHub release ({error}). Use --to vX.Y.Z to select a release"
        ))
    })?;
    tag_from_api(&answer, now)
}

/// The tag of a redirect of the release page, or `None` for each other answer.
pub fn tag_from_redirect(sources: &Sources, answer: &Answer) -> Option<String> {
    if !(300..400).contains(&answer.status) {
        return None;
    }
    let releases = sources.web.strip_suffix("/latest")?;
    let location = answer.location.as_deref()?;
    let tag = location.strip_prefix(releases)?.strip_prefix("/tag/")?;
    check_tag(tag).ok()?;
    Some(tag.to_string())
}

/// The tag of an answer of the API route, or an error that names its cause.
pub fn tag_from_api(answer: &Answer, now: u64) -> Result<String, CoorError> {
    match answer.status {
        200 => {
            let data: serde_json::Value = serde_json::from_str(&answer.body)
                .map_err(|_| CoorError::Service("invalid GitHub release response".into()))?;
            let tag = data["tag_name"]
                .as_str()
                .ok_or_else(|| CoorError::Service("the GitHub release has no tag".into()))?;
            check_tag(tag)
                .map_err(|_| CoorError::Service("the GitHub release has an invalid tag".into()))?;
            Ok(tag.into())
        }
        403 | 429 if is_rate_limited(answer) => Err(rate_limited(answer, now)),
        404 => Err(CoorError::Service(format!(
            "GitHub has no release of {REPOSITORY}. Use --to vX.Y.Z to select a release"
        ))),
        status => Err(CoorError::Service(format!(
            "the GitHub API answered HTTP {status} for the latest release. Try again later, or use --to vX.Y.Z to select a release"
        ))),
    }
}

/// A 429, or a 403 with no remaining requests or with a wait time.
fn is_rate_limited(answer: &Answer) -> bool {
    answer.status == 429
        || answer.remaining.as_deref().map(str::trim) == Some("0")
        || answer.retry_after.is_some()
}

fn rate_limited(answer: &Answer, now: u64) -> CoorError {
    let seconds =
        |text: &Option<String>| text.as_deref().and_then(|t| t.trim().parse::<u64>().ok());
    let reset = seconds(&answer.reset)
        .or_else(|| seconds(&answer.retry_after).map(|wait| now.saturating_add(wait)));
    let when = match reset {
        Some(at) => format!(
            "it resets at {} (in {} min)",
            crate::install::clock::utc_text(at),
            at.saturating_sub(now).div_ceil(60)
        ),
        None => "the reset time is unknown".into(),
    };
    CoorError::Service(format!(
        "the GitHub API rate limit is reached (HTTP {}, no requests remain for this IP address); {when}. Use --to vX.Y.Z to select a release now",
        answer.status
    ))
}

/// One GET that follows no redirect and returns each status as an answer.
pub fn fetch(url: &str) -> Result<Answer, CoorError> {
    let url = crate::url_check::checked_url(url.into())?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .user_agent("coor-release-installer")
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into();
    let mut response = agent
        .get(&url)
        .call()
        .map_err(|error| CoorError::Transport(error.to_string()))?;
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let mut answer = Answer {
        status: response.status().as_u16(),
        location: header("location"),
        remaining: header("x-ratelimit-remaining"),
        reset: header("x-ratelimit-reset"),
        retry_after: header("retry-after"),
        body: String::new(),
    };
    if answer.status == 200 {
        answer.body = response
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_string()
            .map_err(|error| CoorError::Transport(error.to_string()))?;
    }
    Ok(answer)
}

fn note(diag: &mut dyn std::io::Write, text: &str) -> Result<(), CoorError> {
    crate::release_target::note(diag, text)
}

#[cfg(test)]
#[path = "release_latest_tests.rs"]
mod tests;
