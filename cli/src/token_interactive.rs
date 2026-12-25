//! The `--interactive` flow of `coor token issue` (NeoTech/agent-swarm#498).

use std::io::Write;
use std::path::Path;

use crate::args;
use crate::credentials::Token;
use crate::error::{CoorError, EXIT_FAILURE};
use crate::message;
use crate::profile;
use crate::prompt_ui::Prompter;
use crate::settings::Settings;
use crate::token_args::{TokenAction, TokenArgs, ROLES};

/// Parse and run `coor token` with `main`'s stdin and stdout (#498).
pub fn run_with_io(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    stdin: &mut dyn std::io::Read,
    out: &mut dyn Write,
) -> Result<u8, CoorError> {
    let parsed = crate::token_args::parse_token(words)?;
    if parsed.action == TokenAction::Help {
        let usage = format!(
            "{}\n{}",
            crate::token_args::TOKEN_USAGE,
            args::SETTINGS_USAGE
        );
        return out
            .write_all(usage.as_bytes())
            .and_then(|()| out.flush())
            .map(|()| 0)
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")));
    }
    if parsed.interactive && !crate::prompt_ui::on_terminal() {
        return Err(crate::prompt_ui::no_terminal("coor token issue"));
    }
    let settings = crate::settings::load(&parsed.overrides, env)?;
    let credential =
        crate::credentials::load_admin(&settings.home, &settings.channel, &settings.endpoint)?;
    if parsed.interactive {
        let mut ask = Prompter::new(stdin);
        return run(&settings, &credential, &parsed, &mut ask, out);
    }
    super::run(&settings, &credential, &parsed, out)?;
    Ok(0)
}

/// Ask only for omitted issue values, show a summary without secrets, confirm, and run.
pub fn run(
    settings: &Settings,
    credential: &Token,
    args: &TokenArgs,
    ask: &mut Prompter,
    out: &mut dyn Write,
) -> Result<u8, CoorError> {
    let TokenAction::Issue {
        agent,
        role,
        owner,
        out: out_path,
        ttl_days,
        limits,
    } = &args.action
    else {
        return super::run(settings, credential, args, out).map(|()| 0);
    };

    let resolved_agent = if agent.is_empty() {
        ask.ask(out, "Agent id", &|answer| {
            if message::is_agent_id(answer) {
                Ok(answer.to_string())
            } else {
                Err("use 1-64 characters of a-z 0-9 . _ - starting with a letter or a digit".into())
            }
        })?
    } else {
        agent.clone()
    };

    let resolved_role = match role {
        Some(r) => Some(r.clone()),
        None => ask.ask(
            out,
            "Role (reader|sender|worker|coordinator|admin|channel-admin|bridge|ci-reporter, empty for reader)",
            &|answer| {
                if answer.is_empty() {
                    return Ok(None);
                }
                if ROLES.contains(&answer) {
                    Ok(Some(answer.to_string()))
                } else {
                    Err(format!("type one of {} or leave empty for reader", ROLES.join(", ")))
                }
            },
        )?,
    };

    let resolved_out = if out_path.is_empty() {
        ask.ask(out, "Output credentials file (must not exist)", &|answer| {
            if answer.is_empty() {
                return Err("give a file path".into());
            }
            if Path::new(answer).exists() {
                return Err(format!("{answer} exists; give a new file path"));
            }
            Ok(answer.to_string())
        })?
    } else {
        out_path.clone()
    };

    let resolved_owner = match owner {
        Some(o) => Some(o.clone()),
        None => ask.ask(
            out,
            "Owner GitHub login (optional, empty for none)",
            &|answer| {
                if answer.is_empty() {
                    return Ok(None);
                }
                if profile::valid_owner(answer) {
                    Ok(Some(answer.to_string()))
                } else {
                    Err("use 1 to 39 letters, digits or hyphens".into())
                }
            },
        )?,
    };

    let resolved_reason = match &args.reason {
        Some(r) => Some(r.clone()),
        None => ask.ask(
            out,
            "Reason for audit log (optional, empty for none)",
            &|answer| {
                if answer.is_empty() {
                    return Ok(None);
                }
                args::reason(answer.to_string())
                    .map(Some)
                    .map_err(|e| e.to_string())
            },
        )?,
    };

    let mut rows = vec![
        ("channel", settings.channel.as_str().to_string()),
        (
            "broker",
            settings
                .endpoint
                .health_url()?
                .trim_end_matches("/health")
                .to_string(),
        ),
        ("agent", resolved_agent.clone()),
        (
            "role",
            resolved_role
                .as_deref()
                .unwrap_or("reader (default)")
                .to_string(),
        ),
        (
            "owner",
            resolved_owner.as_deref().unwrap_or("none").to_string(),
        ),
        ("out", resolved_out.clone()),
        (
            "reason",
            resolved_reason.as_deref().unwrap_or("none").to_string(),
        ),
    ];
    if let Some(days) = ttl_days {
        rows.push(("ttl_days", days.to_string()));
    }
    if !limits.is_empty() {
        let joined = limits
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ");
        rows.push(("limits", joined));
    }
    if !ask.confirm(out, &format!("coor token issue {resolved_agent}:"), &rows)? {
        writeln!(out, "token issue: not confirmed; nothing changed")
            .and_then(|()| out.flush())
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))?;
        return Ok(EXIT_FAILURE);
    }

    let resolved = TokenArgs {
        overrides: args.overrides.clone(),
        action: TokenAction::Issue {
            agent: resolved_agent,
            role: resolved_role,
            owner: resolved_owner,
            out: resolved_out,
            ttl_days: *ttl_days,
            limits: limits.clone(),
        },
        confirm: args.confirm.clone(),
        reason: resolved_reason,
        jq: args.jq.clone(),
        interactive: false,
    };
    super::run(settings, credential, &resolved, out).map(|()| 0)
}
