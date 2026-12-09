//! The GitHub OAuth device flow (GitHub docs, "Authorizing OAuth apps"; RFC 8628). It keeps the refresh token of an expiring sign-in (NeoTech/agent-swarm#381).

use std::io::Write;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use crate::credentials::Token;
use crate::error::CoorError;
use crate::login::bad_answer;

/// The GitHub tokens of one device sign-in. Neither goes into a file.
pub(crate) struct Grant {
    pub access: Token,
    /// Present when the OAuth app expires its access tokens.
    pub refresh: Option<Token>,
}

/// The form that the broker accepts. A different value counts as absent, so
/// it never stops a sign-in.
fn refresh_token(value: &Value) -> Option<Token> {
    value
        .as_str()
        .filter(|text| {
            text.strip_prefix("ghr_").is_some_and(|rest| {
                (1..=1020).contains(&rest.len())
                    && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
        })
        .and_then(Token::new)
}

#[derive(Deserialize)]
struct Device {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

pub(crate) enum Poll {
    Pending,
    SlowDown,
    Token(Grant),
}

pub(crate) fn poll(value: &Value) -> Result<Poll, CoorError> {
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
            .filter(|token| token.starts_with("gho_") || token.starts_with("ghu_"))
            .and_then(Token::new)
            .map(|access| {
                Poll::Token(Grant {
                    access,
                    refresh: refresh_token(&value["refresh_token"]),
                })
            })
            .ok_or_else(|| bad_answer("GitHub")),
        None => Err(bad_answer("GitHub")),
    }
}

pub(crate) fn device_flow(
    request: impl Fn(&str, &[(&str, &str)]) -> Result<Value, CoorError>,
    client_id: &str,
    scope: &str,
    output: &mut dyn Write,
    mut wait: impl FnMut(Duration),
) -> Result<Grant, CoorError> {
    let started = Instant::now();
    let device = request(
        "login/device/code",
        &[("client_id", client_id), ("scope", scope)],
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
        "Open {} and enter this code:\n\n    {}\n",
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
            Poll::Token(grant) => return Ok(grant),
        }
    }
    Err(CoorError::Transport(
        "the GitHub device code expired".into(),
    ))
}
