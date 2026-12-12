//! The GitHub calls of the creating agent (NeoTech/agent-swarm#304): one fixed list of endpoints, from the GitHub REST API docs ("Self-hosted runners", "Self-hosted runner groups", "GitHub Actions permissions", "Repository contents"). No error text holds an answer of GitHub or the token.

use serde_json::{json, Value};

use crate::channel::Channel;
use crate::credentials::Token;
use crate::endpoint::Endpoint as BrokerEndpoint;
use crate::error::CoorError;
use crate::url_check::checked_url;

const API: &str = "https://api.github.com";
/// Only for a test: a loopback address in place of api.github.com.
pub(super) const ENV_API: &str = "COOR_RUNNER_GITHUB_API";
const API_VERSION: &str = "2022-11-28";
const MAX_ANSWER_BYTES: u64 = 8 * 1024 * 1024;
const PER_PAGE: usize = 100;
/// The most pages of one list: 1000 runners.
const MAX_PAGES: usize = 10;

/// Where the runners of the repository are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Scope {
    /// The repository itself. It needs `Administration` (write): the wide permission.
    Repository,
    /// One runner group of the organization, for this one repository only.
    Group(u64),
}

/// Each call that coor can make with the token. There is no other way to GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Call {
    Repository,
    ForkPolicy,
    Workflows,
    Workflow(String),
    Group(u64),
    GroupRepositories(u64),
    Runners(Scope, usize),
    NewRunner(Scope),
    DeleteRunner(Scope, u64),
    Labels(Scope, u64),
    AddLabels(Scope, u64),
    SetLabels(Scope, u64),
}

/// A failed call: the HTTP status, or 0 when GitHub gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Failure {
    pub what: &'static str,
    pub status: u16,
}

impl Failure {
    /// A later attempt can succeed.
    pub(super) fn is_transient(&self) -> bool {
        self.status == 0 || self.status == 429 || self.status >= 500
    }

    /// The code for the broker (`^[a-z][a-z_]{0,31}$`).
    pub(super) fn code(&self) -> &'static str {
        match self.status {
            0 => "github_unreachable",
            401 => "github_unauthorized",
            403 => "github_forbidden",
            404 => "github_not_found",
            409 => "github_conflict",
            422 => "github_refused",
            _ => "github_error",
        }
    }
}

impl From<Failure> for CoorError {
    fn from(failure: Failure) -> CoorError {
        let text = match failure.status {
            0 => format!("GitHub gave no valid answer: {}", failure.what),
            status => format!("GitHub refused to {}: HTTP {status}", failure.what),
        };
        if failure.is_transient() {
            CoorError::Transport(text)
        } else {
            CoorError::Config(text)
        }
    }
}

/// Percent-encode one path segment (RFC 3986, unreserved characters stay).
fn segment(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

impl Call {
    /// The method and the path. The repository is always the one of the channel.
    pub(super) fn route(&self, channel: &Channel) -> (&'static str, String) {
        let repo = format!("/repos/{}", channel.as_str());
        let org = channel.as_str().split('/').next().unwrap_or_default();
        let base = |scope: &Scope| match scope {
            Scope::Repository => format!("{repo}/actions/runners"),
            Scope::Group(_) => format!("/orgs/{org}/actions/runners"),
        };
        match self {
            Call::Repository => ("GET", repo),
            Call::ForkPolicy => (
                "GET",
                format!("{repo}/actions/permissions/fork-pr-contributor-approval"),
            ),
            Call::Workflows => ("GET", format!("{repo}/contents/.github/workflows")),
            Call::Workflow(name) => (
                "GET",
                format!("{repo}/contents/.github/workflows/{}", segment(name)),
            ),
            Call::Group(id) => ("GET", format!("/orgs/{org}/actions/runner-groups/{id}")),
            Call::GroupRepositories(id) => (
                "GET",
                format!("/orgs/{org}/actions/runner-groups/{id}/repositories?per_page=2"),
            ),
            // An organization has runners of other repositories: only those of the group are read.
            Call::Runners(Scope::Group(id), page) => (
                "GET",
                format!("/orgs/{org}/actions/runner-groups/{id}/runners?per_page={PER_PAGE}&page={page}"),
            ),
            Call::Runners(scope, page) => (
                "GET",
                format!("{}?per_page={PER_PAGE}&page={page}", base(scope)),
            ),
            Call::NewRunner(scope) => ("POST", format!("{}/generate-jitconfig", base(scope))),
            Call::DeleteRunner(scope, id) => ("DELETE", format!("{}/{id}", base(scope))),
            Call::Labels(scope, id) => ("GET", format!("{}/{id}/labels", base(scope))),
            Call::AddLabels(scope, id) => ("POST", format!("{}/{id}/labels", base(scope))),
            Call::SetLabels(scope, id) => ("PUT", format!("{}/{id}/labels", base(scope))),
        }
    }

    fn what(&self) -> &'static str {
        match self {
            Call::Repository => "read the repository",
            Call::ForkPolicy => "read the fork approval policy (Administration: read)",
            Call::Workflows | Call::Workflow(_) => "read the workflow files",
            Call::Group(_) | Call::GroupRepositories(_) => "read the runner group",
            Call::Runners(..) => "list the runners",
            Call::NewRunner(_) => "make a runner config",
            Call::DeleteRunner(..) => "delete a runner",
            Call::Labels(..) => "read the labels of a runner",
            Call::AddLabels(..) | Call::SetLabels(..) => "change the labels of a runner",
        }
    }
}

/// The wire to GitHub. A test gives its own.
pub(super) trait Wire {
    /// Send one call. `Ok` has the status and the body; `Err` means no answer.
    fn send(&self, call: &Call, body: Option<&Value>) -> Result<(u16, String), ()>;
}

/// The HTTPS client with the fine-grained token of one repository.
pub(super) struct Https {
    agent: ureq::Agent,
    api: String,
    channel: Channel,
    token: Token,
}

impl Https {
    pub(super) fn new(
        channel: &Channel,
        token: &Token,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Https, CoorError> {
        let api = match env(ENV_API).filter(|url| !url.is_empty()) {
            None => API.to_string(),
            // The token must not go to another host: plain http is loopback only.
            Some(url) => {
                let parsed = BrokerEndpoint::parse(&url)?;
                if parsed.tls() || parsed.host().contains(':') {
                    return Err(CoorError::Config(format!(
                        "{ENV_API} is for a test on this machine: use plain http and 127.0.0.1"
                    )));
                }
                checked_url(format!("http://{}:{}", parsed.host(), parsed.port()))?
            }
        };
        Ok(Https {
            agent: crate::http::agent(),
            api,
            channel: channel.clone(),
            token: token.clone(),
        })
    }
}

/// GitHub also uses 403 for a rate limit (REST API docs, "Rate limits"). That is not a bad token.
pub(super) fn is_rate_limit(headers: &ureq::http::HeaderMap, text: &str) -> bool {
    text.to_lowercase().contains("rate limit")
        || headers.contains_key("retry-after")
        || headers
            .get("x-ratelimit-remaining")
            .is_some_and(|left| left.as_bytes() == b"0")
}

impl Wire for Https {
    fn send(&self, call: &Call, body: Option<&Value>) -> Result<(u16, String), ()> {
        let (method, path) = call.route(&self.channel);
        let accept = match call {
            Call::Workflow(_) => "application/vnd.github.raw+json",
            _ => "application/vnd.github+json",
        };
        let url = checked_url(format!("{}{path}", self.api)).map_err(|_| ())?;
        let request = ureq::http::Request::builder()
            .method(method)
            .uri(url)
            .header("Accept", accept)
            .header("X-GitHub-Api-Version", API_VERSION)
            .header("Authorization", self.token.authorization());
        // The agent follows no redirect: a renamed repository gives a 301, not the runners of a new one.
        let answer = match body {
            Some(body) => request
                .header("Content-Type", "application/json")
                .body(body.to_string())
                .map_err(|_| ())
                .and_then(|request| self.agent.run(request).map_err(|_| ())),
            None => request
                .body(())
                .map_err(|_| ())
                .and_then(|request| self.agent.run(request).map_err(|_| ())),
        };
        let mut answer = answer?;
        let mut status = answer.status().as_u16();
        let text = answer
            .body_mut()
            .with_config()
            .limit(MAX_ANSWER_BYTES)
            .read_to_string()
            .map_err(|_| ())?;
        if status == 403 && is_rate_limit(answer.headers(), &text) {
            status = 429;
        }
        Ok((status, text))
    }
}

/// One runner of GitHub. `labels` are the custom ones in the form of GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Runner {
    pub id: u64,
    pub name: String,
    pub online: bool,
    pub busy: bool,
    pub labels: Vec<String>,
}

/// The labels of one runner that a person can change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Labels {
    pub custom: Vec<String>,
    /// GitHub shows `self-hosted` as a custom label. coor never changes it.
    pub self_hosted: bool,
}

fn labels_of(value: &Value) -> Option<Labels> {
    let mut custom = value["labels"]
        .as_array()?
        .iter()
        .filter(|label| label["type"].as_str() != Some("read-only"))
        .map(|label| label["name"].as_str().map(String::from))
        .collect::<Option<Vec<_>>>()?;
    let count = custom.len();
    custom.retain(|label| !label.eq_ignore_ascii_case(super::SELF_HOSTED));
    Some(Labels {
        self_hosted: custom.len() < count,
        custom,
    })
}

fn runner_of(value: &Value) -> Option<Runner> {
    Some(Runner {
        id: value["id"].as_u64()?,
        name: value["name"].as_str()?.into(),
        online: value["status"].as_str()? == "online",
        busy: value["busy"].as_bool()?,
        labels: labels_of(value)?.custom,
    })
}

/// The typed calls on a wire.
pub(super) struct GitHub<'a> {
    pub wire: &'a dyn Wire,
}

impl GitHub<'_> {
    fn ask(&self, call: &Call, body: Option<&Value>) -> Result<String, Failure> {
        let failure = |status| Failure {
            what: call.what(),
            status,
        };
        match self.wire.send(call, body) {
            Ok((status, text)) if (200..300).contains(&status) => Ok(text),
            Ok((status, _)) => Err(failure(status)),
            Err(()) => Err(failure(0)),
        }
    }

    pub(super) fn json(&self, call: &Call, body: Option<&Value>) -> Result<Value, Failure> {
        serde_json::from_str(&self.ask(call, body)?).map_err(|_| bad_answer(call))
    }

    pub(super) fn text(&self, call: &Call) -> Result<String, Failure> {
        self.ask(call, None)
    }

    pub(super) fn runners(&self, scope: &Scope) -> Result<Vec<Runner>, Failure> {
        let mut all = Vec::new();
        for page in 1..=MAX_PAGES {
            let call = Call::Runners(scope.clone(), page);
            let value = self.json(&call, None)?;
            let list = value["runners"]
                .as_array()
                .ok_or_else(|| bad_answer(&call))?;
            for runner in list {
                all.push(runner_of(runner).ok_or_else(|| bad_answer(&call))?);
            }
            if list.len() < PER_PAGE {
                return Ok(all);
            }
        }
        // A cut list would show a live runner as gone.
        Err(bad_answer(&Call::Runners(scope.clone(), MAX_PAGES)))
    }

    /// Make one ephemeral runner. Returns its id and its secret config.
    pub(super) fn new_runner(
        &self,
        scope: &Scope,
        name: &str,
        labels: &[String],
    ) -> Result<(u64, String), Failure> {
        let call = Call::NewRunner(scope.clone());
        let group = match scope {
            Scope::Repository => 1,
            Scope::Group(id) => *id,
        };
        let body = json!({"name": name, "runner_group_id": group, "labels": labels});
        let value = self.json(&call, Some(&body))?;
        let id = value["runner"]["id"].as_u64();
        let config = value["encoded_jit_config"].as_str();
        match (id, config) {
            (Some(id), Some(config)) => Ok((id, config.into())),
            _ => Err(bad_answer(&call)),
        }
    }

    /// Delete a runner. `true`: GitHub has no such runner now. `false`: it has a job.
    pub(super) fn delete(&self, scope: &Scope, id: u64) -> Result<bool, Failure> {
        match self.ask(&Call::DeleteRunner(scope.clone(), id), None) {
            Ok(_) => Ok(true),
            Err(Failure { status: 404, .. }) => Ok(true),
            Err(Failure { status: 422, .. }) => Ok(false),
            Err(failure) => Err(failure),
        }
    }

    /// The labels of a runner from a label call.
    pub(super) fn labels(&self, call: &Call, body: Option<&Value>) -> Result<Labels, Failure> {
        labels_of(&self.json(call, body)?).ok_or_else(|| bad_answer(call))
    }
}

fn bad_answer(call: &Call) -> Failure {
    Failure {
        what: call.what(),
        status: 0,
    }
}
