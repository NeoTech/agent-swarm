//! GitHub login administration for issue #77; Cloudflare Worker secrets API and docs/protocol.md section 17.

use std::io::Write;

use super::args::{is_worker_name, DEFAULT_WORKER_NAME};
use super::{cf_api, cf_calls, cf_credentials, interactive, login_options, say};
use crate::channel::Channel;
use crate::credentials::{self, Token};
use crate::error::{CoorError, EXIT_FAILURE};
use crate::http::Client;
use crate::prompt_ui::{self, Prompter};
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
    if options.interactive {
        return Err(prompt_ui::no_terminal("coor admin login"));
    }
    execute(&options, env, out, diag, prompt)
}

fn execute(
    options: &login_options::Options,
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    diag: &mut dyn Write,
    prompt: &mut dyn FnMut(&str) -> Result<String, CoorError>,
) -> Result<(), CoorError> {
    if options.action == "setup" {
        let home = settings::home_dir(&options.settings, env)?;
        let account = cf_credentials::load(&home, options.account.as_deref(), diag)?;
        let api = cf_api::Api::new(&cf_api::base_url(env)?, &account.token);
        let target = cf_calls::Target {
            account_id: account.account_id,
            script: options.worker.clone(),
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
        let token = credentials::load_admin(&settings.home, &settings.channel, &settings.endpoint)?;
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

/// Guided `coor admin login --interactive` with real hidden terminal prompts.
pub(crate) fn run_interactive(
    options: login_options::Options,
    env: &dyn Fn(&str) -> Option<String>,
    ask: &mut Prompter,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    run_interactive_with_prompt(options, env, ask, out, diag, &mut |label| {
        rpassword::prompt_password(label).map_err(|_| {
            CoorError::Io("cannot read a hidden prompt; use an interactive terminal".into())
        })
    })
}

/// Prompt-injected form of `run_interactive` for tests.
pub(crate) fn run_interactive_with_prompt(
    mut options: login_options::Options,
    env: &dyn Fn(&str) -> Option<String>,
    ask: &mut Prompter,
    out: &mut dyn Write,
    diag: &mut dyn Write,
    secret_prompt: &mut dyn FnMut(&str) -> Result<String, CoorError>,
) -> Result<u8, CoorError> {
    if options.action.is_empty() {
        // --name, --account and --rotate-secret belong to setup only (#505 review).
        options.action =
            if options.worker_given || options.account.is_some() || options.rotate_given {
                "setup".into()
            } else {
                ask.choose(out, "Login action", &["setup", "on", "off", "status"])?
            };
    }
    if options.action == "setup" {
        let home = settings::home_dir(&options.settings, env)?;
        let account = interactive::pick_account(&home, options.account.as_deref(), ask, out, diag)?;
        options.account = Some(account.name.clone());
        if !options.worker_given {
            options.worker = ask.ask(
                out,
                &format!("Worker name (empty for {DEFAULT_WORKER_NAME})"),
                &|answer| {
                    if answer.is_empty() {
                        return Ok(DEFAULT_WORKER_NAME.to_string());
                    }
                    if is_worker_name(answer) {
                        Ok(answer.to_string())
                    } else {
                        Err("use 1 to 63 characters of a-z 0-9 and -, starting and ending with a letter or digit".into())
                    }
                },
            )?;
        }
        if !options.rotate_given {
            options.rotate = ask.ask(
                out,
                "Rotate client secret only? [yes|no] (empty for no)",
                &|answer| match answer.to_ascii_lowercase().as_str() {
                    "y" | "yes" => Ok(true),
                    "n" | "no" | "" => Ok(false),
                    _ => Err("type yes or no".into()),
                },
            )?;
        }
        let rows = vec![
            (
                "account",
                format!("{} ({})", account.name, account.account_id),
            ),
            ("worker", options.worker.clone()),
            (
                "rotate secret",
                if options.rotate { "yes" } else { "no" }.to_string(),
            ),
            ("settings folder", home.display().to_string()),
            ("secrets", "prompted hidden at terminal".to_string()),
        ];
        if !ask.confirm(out, "coor admin login setup:", &rows)? {
            say(out, "admin login: not confirmed; nothing changed")?;
            return Ok(EXIT_FAILURE);
        }
    } else {
        if options.settings.channel.is_none() {
            options.settings.channel = Some(ask.ask(out, "Channel (owner/repo)", &|answer| {
                Channel::parse(answer)
                    .map(|_| answer.to_string())
                    .map_err(|e| e.to_string())
            })?);
        }
        if options.action != "status" {
            let loaded = settings::load(&options.settings, env)?;
            let rows = vec![
                ("action", options.action.clone()),
                ("channel", loaded.channel.as_str().to_string()),
                (
                    "broker",
                    loaded
                        .endpoint
                        .health_url()?
                        .trim_end_matches("/health")
                        .to_string(),
                ),
                ("settings folder", loaded.home.display().to_string()),
            ];
            if !ask.confirm(out, &format!("coor admin login {}:", options.action), &rows)? {
                say(out, "admin login: not confirmed; nothing changed")?;
                return Ok(EXIT_FAILURE);
            }
        }
    }
    execute(&options, env, out, diag, secret_prompt)?;
    Ok(0)
}
