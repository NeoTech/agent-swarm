//! The GitHub reader of the terminal console for the Doing line (issue #263); GitHub REST "Get an issue" and rate-limit docs, ureq public API.
use crate::error::CoorError;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The public GitHub REST API. The web console reads the same address.
pub(super) const API: &str = "https://api.github.com";
/// The cache time of one answer, also of a failed one; the web console uses the same.
pub(super) const TTL: Duration = Duration::from_secs(600);
/// Issue #388: the PR state costs three calls, so the reader reads it at most this often for
/// one PR. GitHub gives 60 calls an hour to a client without a credential.
pub(super) const STATE_EVERY: Duration = Duration::from_secs(1800);
/// The answer time of a PR state in the cache: one read interval and one reader cycle.
pub(super) const STATE_TTL: Duration = Duration::from_secs(1800 + 600);
/// The shortest pause after a rate limit answer; the web console uses the same.
const MIN_PAUSE: Duration = Duration::from_secs(60);
/// The longest pause: a bad reset header cannot stop the reader for a day.
const MAX_PAUSE: Duration = Duration::from_secs(3600);
/// The limit of one GitHub call; the web console uses the same.
const CALL_TIMEOUT: Duration = Duration::from_secs(10);
/// The largest answer body that the reader reads.
const MAX_BYTES: u64 = 1024 * 1024;
/// The most cached answers; older entries are dropped when they expire.
const MAX_ENTRIES: usize = 500;

/// The fields of an issue or a pull request that the Doing rules and the PR lease lines use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Issue {
    pub closed: bool,
    pub labels: Vec<String>,
    /// Issue #293: the title, true for a pull request, and the issues that a PR body references.
    pub title: String,
    pub pr: bool,
    pub refs: Vec<u64>,
}

/// The result of one read: data (`None` for an error) or a rate limit pause.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Fetch<T = Issue> {
    Data(Option<T>),
    Paused(Duration),
}

/// The answers by issue or PR number of the channel repository.
pub(super) struct Cache<T = Issue> {
    entries: HashMap<u64, (Instant, Option<T>)>,
    pending: HashSet<u64>,
    pause: Option<Instant>,
    /// How long one answer stays fresh.
    ttl: Duration,
}

impl<T> Default for Cache<T> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            pending: HashSet::new(),
            pause: None,
            ttl: TTL,
        }
    }
}

impl<T> Cache<T> {
    /// An empty cache whose answers stay fresh for `ttl`.
    pub fn with_ttl(ttl: Duration) -> Self {
        Self {
            ttl,
            ..Self::default()
        }
    }
    /// The data of a number while its answer is fresh. `None`: not loaded, an error or expired.
    pub fn get(&self, number: u64, now: Instant) -> Option<&T> {
        self.entries
            .get(&number)
            .filter(|(expires, _)| *expires > now)
            .and_then(|(_, data)| data.as_ref())
    }
    /// The numbers to read now. It marks them pending, so each is asked once.
    pub fn wanted(&mut self, numbers: &[u64], now: Instant) -> Vec<u64> {
        if self.pause.is_some_and(|until| until > now) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for &number in numbers {
            let fresh = self
                .entries
                .get(&number)
                .is_some_and(|(expires, _)| *expires > now);
            if !fresh && !self.pending.contains(&number) && !out.contains(&number) {
                out.push(number);
            }
        }
        self.pending.extend(out.iter().copied());
        out
    }
    /// Keep one answer. A pause keeps no data: the number is asked again after the pause.
    pub fn loaded(&mut self, number: u64, fetch: Fetch<T>, now: Instant) {
        self.pending.remove(&number);
        match fetch {
            Fetch::Data(data) => {
                self.entries.insert(number, (now + self.ttl, data));
            }
            Fetch::Paused(wait) => self.pause = Some(now + wait),
        }
        if self.entries.len() > MAX_ENTRIES {
            self.entries.retain(|_, (expires, _)| *expires > now);
        }
    }
}

/// The state, label names, title and PR fields of a GitHub issue answer. Other fields are ignored.
pub(super) fn parse(value: &Value) -> Option<Issue> {
    let title = value["title"].as_str()?;
    let labels = value["labels"].as_array()?;
    let pr = !value["pull_request"].is_null();
    Some(Issue {
        title: title.to_owned(),
        pr,
        refs: if pr {
            super::pr_lease::refs(value["body"].as_str())
        } else {
            Vec::new()
        },
        closed: value["state"] == "closed",
        labels: labels
            .iter()
            .filter_map(|label| label["name"].as_str().map(str::to_owned))
            .collect(),
    })
}

/// The pause after a 403 or 429: the later of `x-ratelimit-reset` and a
/// `retry-after` in seconds, at least one minute and at most one hour.
pub(super) fn pause(reset: Option<&str>, retry_after: Option<&str>, now_unix: u64) -> Duration {
    let number = |text: Option<&str>| text.and_then(|t| t.trim().parse::<u64>().ok());
    let reset = number(reset).map_or(0, |at| at.saturating_sub(now_unix));
    let retry = number(retry_after).unwrap_or(0);
    Duration::from_secs(reset.max(retry)).clamp(MIN_PAUSE, MAX_PAUSE)
}

/// The HTTP client of the reader: no credential, no cookie, no redirect, a short deadline.
pub(super) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(CALL_TIMEOUT))
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .user_agent(crate::http::user_agent())
        .build()
        .into()
}

/// The answer of one GitHub call: a JSON body, a rate limit pause or any other failure.
pub(super) enum Got {
    Json(Value),
    Paused(Duration),
    Failed,
}

/// One GET of a checked URL without a credential. 403 and 429 give a pause; each other failure
/// gives `Failed`.
pub(super) fn get_json(agent: &ureq::Agent, url: &str) -> Got {
    let Ok(mut response) = agent
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .call()
    else {
        return Got::Failed;
    };
    let status = response.status().as_u16();
    if status == 403 || status == 429 {
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };
        let (reset, retry) = (header("x-ratelimit-reset"), header("retry-after"));
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        return Got::Paused(pause(reset.as_deref(), retry.as_deref(), now));
    }
    if status != 200 {
        return Got::Failed;
    }
    response
        .body_mut()
        .with_config()
        .limit(MAX_BYTES)
        .read_to_string()
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map_or(Got::Failed, Got::Json)
}

/// Read one issue or PR of `repo` without a credential. A refused URL is an error;
/// each other failure is `Data(None)`, which shows as `issue?`.
pub(super) fn fetch(
    agent: &ureq::Agent,
    base: &str,
    repo: &str,
    number: u64,
) -> Result<Fetch, CoorError> {
    let url = crate::url_check::checked_url(format!("{base}/repos/{repo}/issues/{number}"))?;
    Ok(match get_json(agent, &url) {
        Got::Paused(wait) => Fetch::Paused(wait),
        Got::Failed => Fetch::Data(None),
        Got::Json(value) => Fetch::Data(parse(&value)),
    })
}

/// Issue #263: the GitHub reader of the Doing line. It reads without a credential,
/// one number at a time, and stops the batch at a rate limit answer.
pub(super) fn reader(
    repo: String,
    requests: std::sync::mpsc::Receiver<Vec<u64>>,
    updates: std::sync::mpsc::Sender<super::Update>,
) {
    reader_at(API, &repo, requests, &updates);
}

/// `reader` with the GitHub address as an argument, so that a test can use a local server.
pub(super) fn reader_at(
    base: &str,
    repo: &str,
    requests: std::sync::mpsc::Receiver<Vec<u64>>,
    updates: &std::sync::mpsc::Sender<super::Update>,
) {
    let agent = agent();
    // When the state of each PR was read: a state is read at most once in `STATE_EVERY`.
    let mut stated: HashMap<u64, Instant> = HashMap::new();
    for batch in requests {
        let mut paused = None;
        for number in batch {
            let mut fetch = match paused {
                Some(wait) => Fetch::Paused(wait),
                None => fetch(&agent, base, repo, number).unwrap_or(Fetch::Data(None)),
            };
            // Issue #388: an open pull request also gets its blocker state, with the same
            // pause. A pause there drops the issue answer too, so that both are asked after
            // the pause. A closed or merged PR has no blocker state, and a fresh one is kept.
            let mut state = None;
            let open_pr = matches!(&fetch, Fetch::Data(Some(issue)) if issue.pr && !issue.closed);
            let fresh = stated
                .get(&number)
                .is_some_and(|at| at.elapsed() < STATE_EVERY);
            if open_pr && !fresh {
                match super::pr_state::fetch(&agent, base, repo, number)
                    .unwrap_or(Fetch::Data(None))
                {
                    Fetch::Paused(wait) => fetch = Fetch::Paused(wait),
                    other => {
                        stated.insert(number, Instant::now());
                        state = Some(other);
                    }
                }
            }
            if let Fetch::Paused(wait) = fetch {
                paused = Some(wait);
            }
            if updates.send(super::Update::Github(number, fetch)).is_err() {
                return;
            }
            if let Some(state) = state {
                if updates.send(super::Update::PrState(number, state)).is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "github_reader_tests.rs"]
mod reader_tests;
