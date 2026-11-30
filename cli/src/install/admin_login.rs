//! GitHub login administration for issue #77; Cloudflare Worker secrets API and docs/protocol.md section 17.

use std::io::Write;

use super::{cf_api, cf_calls, cf_credentials, login_options, say};
use crate::credentials::{self, Token};
use crate::error::CoorError;
use crate::http::Client;
use crate::settings;

const CLIENT_ID: &str = "COOR_GITHUB_CLIENT_ID";
const CLIENT_SECRET: &str = "COOR_GITHUB_CLIENT_SECRET";

/// Read from the controlling terminal with echo disabled. Redirected stdin
/// is not a secret source. The prompt library restores terminal settings.
pub fn run(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    run_with_prompt(words, env, out, diag, &mut |label| {
        rpassword::prompt_password(label).map_err(|_| {
            CoorError::Io("cannot read a hidden prompt; use an interactive terminal".into())
        })
    })
}

fn input(
    prompt: &mut dyn FnMut(&str) -> Result<String, CoorError>,
    label: &str,
    client_id: bool,
) -> Result<Token, CoorError> {
    // A prompt implementation must never put its input into an error.
    let value = prompt(label).map_err(|_| CoorError::Io("cannot read a hidden prompt".into()))?;
    let valid = if client_id {
        (1..=100).contains(&value.len())
            && value.bytes().enumerate().all(|(index, b)| {
                b.is_ascii_alphanumeric() || b == b'_' || (index > 0 && b == b'.')
            })
    } else {
        (1..=4096).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_graphic())
    };
    if !valid {
        return Err(CoorError::Usage(
            "invalid OAuth app input; no value was sent".into(),
        ));
    }
    Token::new(&value).ok_or_else(|| CoorError::Usage("invalid OAuth app input".into()))
}

fn secret_error(error: CoorError, name: &str) -> CoorError {
    // Do not trust server error text: it can echo either submitted value,
    // including JSON-escaped copies. Keep the HTTP status and API code.
    match error {
        CoorError::Cloudflare { status, code, .. } => CoorError::Cloudflare {
            status,
            code,
            message: format!("cannot store {name}; check the Worker and deploy credential"),
        },
        _ => CoorError::Transport(format!(
            "cannot store {name}; check the connection and retry"
        )),
    }
}

/// Prompt injection permits local tests without terminal input or real secrets.
pub fn run_with_prompt(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    diag: &mut dyn Write,
    prompt: &mut dyn FnMut(&str) -> Result<String, CoorError>,
) -> Result<(), CoorError> {
    let Some(options) = login_options::parse(words)? else {
        return say(out, login_options::USAGE);
    };
    if options.action == "setup" {
        let home = settings::home_dir(&options.settings, env)?;
        let account = cf_credentials::load(&home, options.account.as_deref(), diag)?;
        let api = cf_api::Api::new(&cf_api::base_url(env)?, &account.token);
        let target = cf_calls::Target {
            account_id: account.account_id,
            script: options.worker,
        };
        // Read and validate both fields before the first mutation.
        let id = if options.rotate {
            None
        } else {
            Some(input(prompt, "GitHub OAuth Client ID: ", true)?)
        };
        let secret = input(prompt, "GitHub OAuth client secret: ", false)?;
        if let Some(id) = id {
            cf_calls::put_secret(&api, &target, CLIENT_ID, &id)
                .map_err(|e| secret_error(e, CLIENT_ID))?;
            say(out, "COOR_GITHUB_CLIENT_ID saved")?;
        }
        cf_calls::put_secret(&api, &target, CLIENT_SECRET, &secret)
            .map_err(|e| secret_error(e, CLIENT_SECRET))?;
        say(out, "COOR_GITHUB_CLIENT_SECRET saved")
    } else {
        let settings = settings::load(&options.settings, env)?;
        let token = credentials::load_admin(&settings.home, &settings.channel)?;
        let client = Client::new(&settings.endpoint, &settings.channel, &token);
        let answer = if options.action == "status" {
            client.get_json("login/config")?
        } else {
            client.put_json(
                "login/config",
                &serde_json::json!({"login": options.action}),
            )?
        };
        let saved = answer["login"]
            .as_str()
            .filter(|value| matches!(*value, "on" | "off"))
            .ok_or_else(|| {
                CoorError::Protocol("the login config response has no valid saved value".into())
            })?;
        say(out, &format!("login: {saved}"))
    }
}
