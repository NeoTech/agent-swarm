//! GitHub device authorization and channel credential exchange (GitHub OAuth app documentation, docs/protocol.md).

use serde_json::{json, Value};
use std::io::Write;

use crate::credentials::{self, Token};
use crate::error::CoorError;
use crate::login_device::{device_flow, Grant};
use crate::settings;

type Response = ureq::http::Response<ureq::Body>;

/// The addresses of GitHub, and the wait between two polls. A test gives its own.
pub(crate) struct GitHub<'a> {
    pub site: &'a str,
    pub api: &'a str,
    pub wait: fn(std::time::Duration),
}

const GITHUB: GitHub = GitHub {
    site: "https://github.com",
    api: "https://api.github.com",
    wait: std::thread::sleep,
};
use crate::login_options::{parse, HELP};

fn response(answer: Result<Response, ureq::Error>, service: &str) -> Result<Value, CoorError> {
    let transport = |_| CoorError::Transport(format!("could not read the {service} response"));
    let mut answer = answer.map_err(transport)?;
    let status = answer.status();
    if status == 429 {
        if let Some(seconds) = answer
            .headers()
            .get("Retry-After")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
        {
            return Err(CoorError::Transport(format!(
                "{service} limited login requests, retry in {seconds} seconds"
            )));
        }
    }
    if !status.is_success() {
        let details = if service == "GitHub" {
            answer
                .body_mut()
                .with_config()
                .limit(16_384)
                .read_to_string()
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .map(|value| {
                    ["error", "error_description"]
                        .iter()
                        .filter_map(|key| value[*key].as_str())
                        .map(|text| {
                            text.chars()
                                .filter(|ch| !ch.is_control())
                                .take(1024)
                                .collect::<String>()
                        })
                        .filter(|text| !text.is_empty())
                        .collect::<Vec<_>>()
                        .join(": ")
                })
                .filter(|text| !text.is_empty())
                .map(|text| format!(": {text}"))
                .unwrap_or_default()
        } else if let Some(text) = crate::access::refusal(&mut answer) {
            // Only a fixed text for a known access code: broker error text stays private.
            return Err(CoorError::Refused {
                status: status.as_u16(),
                code: text.0.into(),
                message: text.1.into(),
            });
        } else {
            String::new()
        };
        return Err(CoorError::Transport(format!(
            "{service} refused login (HTTP {status}){details}"
        )));
    }
    let body = answer
        .body_mut()
        .with_config()
        .limit(16_384)
        .read_to_string()
        .map_err(transport)?;
    serde_json::from_str(&body).map_err(|_| bad_answer(service))
}

pub(crate) fn github_request(
    agent: &ureq::Agent,
    base: &str,
    path: &str,
    form: &[(&str, &str)],
) -> Result<Value, CoorError> {
    let url = crate::url_check::checked_url(format!("{base}/{path}"))?;
    response(
        agent
            .post(&url)
            .header("Accept", "application/json")
            .send_form(form.iter().copied()),
        "GitHub",
    )
}

pub(crate) fn bad_answer(service: &str) -> CoorError {
    CoorError::Protocol(format!("invalid {service} login response"))
}

fn broker_token(text: &str) -> Option<Token> {
    let (id, secret) = text.strip_prefix("coor1.")?.split_once('.')?;
    (id.len() == 16
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && secret.len() == 43
        && secret
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
    .then(|| Token::new(text))
    .flatten()
}

/// Get a new channel credential after fresh OAuth approval.
pub fn run(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    output: &mut dyn Write,
) -> Result<String, CoorError> {
    if words == ["--help"] || words == ["-h"] {
        return Ok(HELP.into());
    }
    let options = parse(words)?;
    let settings = settings::load(&options.settings, env)?;
    if !settings.endpoint.tls() {
        return Err(CoorError::Config(
            "login requires an HTTPS broker address".into(),
        ));
    }
    let console = options.role.as_deref() == Some("console");
    let previous = options
        .refresh
        .then(|| {
            if console {
                credentials::load_console(&settings.home, &settings.channel, &settings.endpoint)
            } else {
                credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)
            }
        })
        .transpose()?;
    // A console session renews its stored sign-in (#381): no device code, and the coor token stays.
    if let Some(session) = previous.as_ref().filter(|_| console) {
        if let Some(done) = crate::login_renew::renew_console(&settings, session, output)? {
            return Ok(done);
        }
    }

    let role = if options.refresh { None } else { options.role };
    let identity = sign_in_at(
        &GITHUB,
        &settings,
        (options.agent, role, previous),
        console,
        options.private_repo,
        output,
    )?;
    let worker = login_worker(options.settings.worker_url, env);
    let saved = finish(&settings, worker.as_deref(), console, &identity, output)?;
    // The channel notes (#338) follow the saved line. A console session is not an agent.
    let notes = if console {
        String::new()
    } else {
        crate::notes::after_sign_in(&settings, &identity.token, output)
    };
    Ok(saved + &notes)
}

/// Store the credential, then (not for a console session) write the agent id
/// of the token into config.toml (#424). `worker` is the broker address of
/// the option or the environment: a folder without one gets it.
pub(crate) fn finish(
    settings: &settings::Settings,
    worker: Option<&str>,
    console: bool,
    identity: &Identity,
    output: &mut dyn Write,
) -> Result<String, CoorError> {
    let mut saved = save(settings, console, identity)?;
    if console {
        return Ok(saved);
    }
    let result = crate::login_config::record(
        &settings.home,
        worker,
        settings.channel.as_str(),
        &identity.agent,
    );
    let (line, warning) = crate::login_config::report(&settings.home, &identity.agent, result);
    saved.push_str(&line);
    let other = crate::login_config::other_worker(&settings.home, worker);
    for warning in [warning, other].into_iter().flatten() {
        // A failed write to stderr must not stop the login after the files are written.
        let _ = writeln!(output, "{warning}");
    }
    Ok(saved)
}

/// The broker address that the login writes into a folder without one: the
/// `--worker-url` option, else `COOR_WORKER_URL`. A value of the file is not
/// written again. An empty value is no value.
pub(crate) fn login_worker(
    flag: Option<String>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    flag.or_else(|| env(settings::ENV_WORKER_URL))
        .filter(|url| !url.trim().is_empty())
}

/// Store the new credential of `coor login` and `coor login --refresh`. On an
/// error the caller drops `identity`, and the drop revokes the token (#254).
fn save(
    settings: &settings::Settings,
    console: bool,
    identity: &Identity,
) -> Result<String, CoorError> {
    if console {
        credentials::store_console(
            &settings.home,
            &settings.channel,
            &settings.endpoint,
            &identity.token,
        )?;
    } else {
        credentials::store_channel(
            &settings.home,
            &settings.channel,
            &settings.endpoint,
            &identity.token,
        )?;
    }
    Ok(format!(
        "Saved the channel credential for {} ({}).\n",
        identity.agent, identity.role
    ))
}

/// The broker-assigned identity and its protected channel credential.
///
/// The drop revokes the token if no credentials file holds it (#254). So
/// each refusal or error after the sign-in, in `coor login` and in
/// `coor join`, ends the new token on the broker.
pub(crate) struct Identity {
    pub agent: String,
    pub role: String,
    pub token: Token,
}

impl Drop for Identity {
    fn drop(&mut self) {
        crate::issued::settle_to_stderr(&self.token);
    }
}

/// Share the existing device flow with join without parsing its display text.
pub(crate) fn sign_in(
    settings: &settings::Settings,
    alias: Option<String>,
    role: Option<String>,
    previous: Option<Token>,
    output: &mut dyn Write,
) -> Result<Identity, CoorError> {
    let console = role.as_deref() == Some("console");
    let request = (alias, role, previous);
    sign_in_at(&GITHUB, settings, request, console, false, output)
}

/// The device flow, the check of the token scopes and the exchange. The GitHub
/// token goes to the broker, so the user sees the broker and the app first.
pub(crate) fn sign_in_at(
    github: &GitHub,
    settings: &settings::Settings,
    (alias, role, previous): (Option<String>, Option<String>, Option<Token>),
    console: bool,
    private_repo: bool,
    output: &mut dyn Write,
) -> Result<Identity, CoorError> {
    let agent = crate::http::agent();
    let url = settings.endpoint.http_url(&settings.channel, "login")?;
    let config = response(agent.get(&url).call(), "broker")?;
    let client_id = config["client_id"]
        .as_str()
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 100
                && id.bytes().enumerate().all(|(index, byte)| {
                    byte.is_ascii_alphanumeric() || byte == b'_' || (index > 0 && byte == b'.')
                })
        })
        .ok_or_else(|| bad_answer("broker"))?;
    writeln!(
        output,
        "Sign in to the broker {} with the GitHub app {client_id}. The broker gets the GitHub token.",
        settings.endpoint.base_url()?
    )
    .map_err(|_| CoorError::Io("cannot show the broker of the sign-in".into()))?;
    let request =
        |path: &str, form: &[(&str, &str)]| github_request(&agent, github.site, path, form);
    let scope = if private_repo { "repo" } else { "" };
    let mut grant = device_flow(request, client_id, scope, output, github.wait)?;
    crate::login_scope::check(&agent, github.api, &grant.access, private_repo, client_id)?;
    // Only a console session is renewed by the broker (#381): no other login sends the refresh token.
    grant.refresh = grant.refresh.filter(|_| console);
    exchange(&agent, settings, &url, grant, alias, role, previous)
}

/// Trade the GitHub token for a coor token. The new token is tracked at once:
/// an answer that is not complete revokes it before the error (#254).
pub(crate) fn exchange(
    agent: &ureq::Agent,
    settings: &settings::Settings,
    url: &str,
    github: Grant,
    alias: Option<String>,
    role: Option<String>,
    previous: Option<Token>,
) -> Result<Identity, CoorError> {
    let mut payload = json!({});
    if let Some(alias) = alias {
        payload["agent"] = json!(alias);
    }
    if let Some(role) = role {
        payload["role"] = json!(role);
    }
    let mut exchange = agent
        .post(url)
        .header("Authorization", github.access.authorization())
        .header("Content-Type", "application/json");
    if let Some(refresh) = &github.refresh {
        // A header, not a body field: an older broker refuses a body key and ignores a header.
        exchange = exchange.header(
            "X-Coor-GitHub-Refresh",
            refresh.authorization().trim_start_matches("Bearer "),
        );
    }
    if let Some(previous) = previous {
        exchange = exchange.header(
            "X-Coor-Refresh",
            previous.authorization().trim_start_matches("Bearer "),
        );
    }
    let answer = response(exchange.send(payload.to_string().as_str()), "broker")?;
    drop(github);
    if let Some(text) = crate::access::pending_request(&answer) {
        return Err(CoorError::Refused {
            status: 202,
            code: "access_pending".into(),
            message: text,
        });
    }
    let token = answer["token"]
        .as_str()
        .and_then(broker_token)
        .ok_or_else(|| bad_answer("broker"))?;
    crate::issued::track(&settings.endpoint, &settings.channel, &token);
    let name = answer["agent"]
        .as_str()
        .filter(|name| name.starts_with("gh-") && crate::message::is_agent_id(name));
    let role = answer["role"]
        .as_str()
        .filter(|role| matches!(*role, "reader" | "sender" | "worker" | "console"));
    let (Some(name), Some(role)) = (name, role) else {
        crate::issued::settle_to_stderr(&token);
        return Err(bad_answer("broker"));
    };
    Ok(Identity {
        agent: name.into(),
        role: role.into(),
        token,
    })
}

#[cfg(test)]
#[path = "login_tests.rs"]
mod tests;
