//! GitHub device authorization and channel credential exchange (GitHub OAuth app documentation, docs/protocol.md).

use std::io::Write;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::credentials::{self, Token};
use crate::error::CoorError;
use crate::settings::{self, Overrides};

type Response = ureq::http::Response<ureq::Body>;

const GITHUB: &str = "https://github.com";
const USAGE: &str = "Usage: coor login --channel <owner/repo> [--agent <name>] [--role reader|sender|worker] [--refresh] [--worker-url <url>] [--home <dir>]\n";

#[derive(Default)]
struct Options {
    settings: Overrides,
    agent: Option<String>,
    role: Option<String>,
    refresh: bool,
}

fn parse(words: &[String]) -> Result<Options, CoorError> {
    let mut options = Options::default();
    let mut args = words.iter();
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--channel" => &mut options.settings.channel,
            "--worker-url" => &mut options.settings.worker_url,
            "--home" => &mut options.settings.home,
            "--agent" => &mut options.agent,
            "--role" => &mut options.role,
            "--refresh" if !options.refresh => {
                options.refresh = true;
                continue;
            }
            _ => return Err(CoorError::Usage(USAGE.trim_end().into())),
        };
        if slot.is_some() {
            return Err(CoorError::Usage("a login option was given twice".into()));
        }
        *slot = Some(
            args.next()
                .filter(|arg| !arg.is_empty() && !arg.starts_with("--"))
                .ok_or_else(|| CoorError::Usage("a login option needs a value".into()))?
                .clone(),
        );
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
        .is_some_and(|role| !matches!(role, "reader" | "sender" | "worker"))
    {
        return Err(CoorError::Usage(
            "the login role must be reader, sender or worker".into(),
        ));
    }
    if options.refresh && (options.agent.is_some() || options.role.is_some()) {
        return Err(CoorError::Usage(
            "refresh keeps the existing agent and role limit".into(),
        ));
    }
    Ok(options)
}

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
        return Err(CoorError::Transport(format!(
            "{service} refused login (HTTP {status})"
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

fn bad_answer(service: &str) -> CoorError {
    CoorError::Protocol(format!("invalid {service} login response"))
}

#[derive(Deserialize)]
struct Device {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

enum Poll {
    Pending,
    SlowDown,
    Token(Token),
}

fn poll(value: &Value) -> Result<Poll, CoorError> {
    match value["error"].as_str() {
        Some("authorization_pending") => Ok(Poll::Pending),
        Some("slow_down") => Ok(Poll::SlowDown),
        Some("expired_token") => Err(CoorError::Transport(
            "the GitHub device code expired".into(),
        )),
        Some("access_denied") => Err(CoorError::Transport(
            "GitHub authorization was denied".into(),
        )),
        Some(_) => Err(CoorError::Transport(
            "GitHub refused device authorization".into(),
        )),
        None if value["error"].is_null() => value["access_token"]
            .as_str()
            .filter(|token| token.starts_with("gho_"))
            .and_then(Token::new)
            .map(Poll::Token)
            .ok_or_else(|| bad_answer("GitHub")),
        None => Err(bad_answer("GitHub")),
    }
}

fn device_flow(
    request: impl Fn(&str, &[(&str, &str)]) -> Result<Value, CoorError>,
    client_id: &str,
    output: &mut dyn Write,
    mut wait: impl FnMut(Duration),
) -> Result<Token, CoorError> {
    let started = Instant::now();
    let device = request(
        "device/code",
        &[("client_id", client_id), ("scope", "repo")],
    )?;
    let device: Device = serde_json::from_value(device).map_err(|_| bad_answer("GitHub"))?;
    if device.verification_uri != "https://github.com/login/device"
        || !device.user_code.split_once('-').is_some_and(|(a, b)| {
            [a, b].iter().all(|part| {
                part.len() == 4
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            })
        })
        || Token::new(&device.device_code).is_none()
        || !(1..=3600).contains(&device.expires_in)
        || !(1..=300).contains(&device.interval)
    {
        return Err(bad_answer("GitHub"));
    }
    writeln!(
        output,
        "Open {} and enter {}.",
        device.verification_uri, device.user_code
    )
    .and_then(|()| output.flush())
    .map_err(|_| CoorError::Io("cannot show the GitHub device instructions".into()))?;
    let expiry = Duration::from_secs(device.expires_in);
    let mut interval = Duration::from_secs(device.interval);
    let form = [
        ("client_id", client_id),
        ("device_code", device.device_code.as_str()),
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
    ];
    while started.elapsed().saturating_add(interval) < expiry {
        wait(interval);
        if started.elapsed() >= expiry {
            break;
        }
        match poll(&request("login/oauth/access_token", &form)?)? {
            Poll::Pending => {}
            Poll::SlowDown => interval += Duration::from_secs(5),
            Poll::Token(token) => return Ok(token),
        }
    }
    Err(CoorError::Transport(
        "the GitHub device code expired".into(),
    ))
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
        return Ok(USAGE.into());
    }
    let options = parse(words)?;
    let settings = settings::load(&options.settings, env)?;
    if !settings.endpoint.tls() {
        return Err(CoorError::Config(
            "login requires an HTTPS broker address".into(),
        ));
    }
    let previous = options
        .refresh
        .then(|| credentials::load_channel(&settings.home, &settings.channel))
        .transpose()?;

    let agent = crate::http::agent();
    let url = settings.endpoint.http_url(&settings.channel, "login");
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
    let github = |path: &str, form: &[(&str, &str)]| {
        response(
            agent
                .post(format!("{GITHUB}/{path}"))
                .header("Accept", "application/json")
                .send_form(form.iter().copied()),
            "GitHub",
        )
    };
    let github_token = device_flow(github, client_id, output, std::thread::sleep)?;
    let mut payload = json!({});
    if let Some(alias) = options.agent {
        payload["agent"] = json!(alias);
    }
    if let Some(role) = options.role {
        payload["role"] = json!(role);
    }
    let mut exchange = agent
        .post(&url)
        .header("Authorization", github_token.authorization())
        .header("Content-Type", "application/json");
    if let Some(previous) = previous {
        exchange = exchange.header(
            "X-Coor-Refresh",
            previous.authorization().trim_start_matches("Bearer "),
        );
    }
    let answer = response(exchange.send(payload.to_string().as_str()), "broker")?;
    drop(github_token);
    let token = answer["token"]
        .as_str()
        .and_then(broker_token)
        .ok_or_else(|| bad_answer("broker"))?;
    let name = answer["agent"]
        .as_str()
        .filter(|name| name.starts_with("gh-") && crate::message::is_agent_id(name))
        .ok_or_else(|| bad_answer("broker"))?;
    let role = answer["role"]
        .as_str()
        .filter(|role| matches!(*role, "reader" | "sender" | "worker"))
        .ok_or_else(|| bad_answer("broker"))?;
    credentials::store_channel(&settings.home, &settings.channel, &token)?;
    Ok(format!(
        "Saved the channel credential for {name} ({role}).\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn device_flow_polls_at_the_required_interval_and_shows_only_the_user_code() {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).unwrap();
        let suffix: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let device_code = format!("device-{suffix}");
        let access_token = format!("gho_{suffix}");
        let calls = Cell::new(0);
        let github = |path: &str, form: &[(&str, &str)]| {
            let call = calls.get();
            calls.set(call + 1);
            if call == 0 {
                assert_eq!(path, "device/code");
                assert!(form.contains(&("client_id", "public-client")));
                Ok(json!({
                    "device_code": device_code, "user_code": "ABCD-WXYZ",
                    "verification_uri": "https://github.com/login/device",
                    "expires_in": 900, "interval": 5
                }))
            } else {
                assert_eq!(path, "login/oauth/access_token");
                assert!(form.contains(&("device_code", device_code.as_str())));
                Ok(match call {
                    1 => json!({"error": "authorization_pending"}),
                    2 => json!({"error": "slow_down"}),
                    _ => json!({"access_token": access_token}),
                })
            }
        };
        let mut waits = Vec::new();
        let mut output = Vec::new();
        let found = device_flow(github, "public-client", &mut output, |interval| {
            waits.push(interval.as_secs());
        })
        .unwrap();
        assert!(found.authorization() == format!("Bearer {access_token}"));
        assert_eq!(waits, [5, 5, 10]);
        let output = String::from_utf8(output).unwrap();
        assert_eq!(
            output,
            "Open https://github.com/login/device and enter ABCD-WXYZ.\n"
        );
        assert!(!output.contains(&suffix));
    }

    #[test]
    fn rejects_denial_bad_options_and_plain_http_without_a_network_call() {
        assert!(poll(&json!({"error": "access_denied"})).is_err());
        assert!(poll(&json!({"error": "expired_token"})).is_err());
        assert!(parse(&["--role".into(), "admin".into()]).is_err());
        let flags =
            ["--worker-url", "http://localhost", "--channel", "test/repo"].map(String::from);
        let home = std::env::temp_dir().join(format!("coor-login-{}", std::process::id()));
        let env = |key: &str| (key == "COOR_HOME").then(|| home.to_string_lossy().into_owned());
        assert!(
            matches!(run(&flags, &env, &mut Vec::new()), Err(CoorError::Config(text)) if text.contains("HTTPS"))
        );
    }
}
