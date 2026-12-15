//! The `--interactive` flow of `coor install` (NeoTech/agent-swarm#498).

use std::io::Write;

use super::args::{is_worker_name, InstallArgs, DEFAULT_BUNDLE_DIR, DEFAULT_WORKER_NAME};
use super::{cf_api, cf_credentials, say};
use crate::error::{CoorError, EXIT_FAILURE};
use crate::prompt_ui::Prompter;
use crate::settings::{self, Overrides};

/// Select an account with `ask` when `wanted` is `None` and more than one
/// account exists in `cloudflare.json`.
pub fn pick_account(
    home: &std::path::Path,
    wanted: Option<&str>,
    ask: &mut Prompter,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<cf_credentials::Account, CoorError> {
    if wanted.is_some() {
        return cf_credentials::load(home, wanted, diag);
    }
    let mut accounts = cf_credentials::list(home, diag)?;
    if accounts.len() == 1 {
        return Ok(accounts.remove(0));
    }
    let names: Vec<&str> = accounts.iter().map(|a| a.name.as_str()).collect();
    let picked = ask.choose(out, "Cloudflare account", &names)?;
    accounts
        .into_iter()
        .find(|a| a.name == picked)
        .ok_or_else(|| CoorError::Config("no Cloudflare credential entry selected".into()))
}

/// Ask only for omitted install values, show a summary without tokens, confirm, and run.
pub fn run(
    args: &InstallArgs,
    env: &dyn Fn(&str) -> Option<String>,
    ask: &mut Prompter,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    let home = settings::home_dir(
        &Overrides {
            home: args.home.clone(),
            ..Overrides::default()
        },
        env,
    )?;
    let account = pick_account(&home, args.account.as_deref(), ask, out, diag)?;
    let mut selected = args.clone();
    selected.account = Some(account.name.clone());

    if !selected.name_given {
        selected.name = ask.ask(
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

    if !selected.rollback && selected.release.is_none() && !selected.bundle_given {
        let source = ask.choose(out, "Install source", &["bundle", "release", "rollback"])?;
        match source.as_str() {
            "bundle" => {
                selected.bundle = ask.ask(
                    out,
                    &format!("Bundle folder (empty for {DEFAULT_BUNDLE_DIR})"),
                    &|answer| {
                        Ok(if answer.is_empty() {
                            DEFAULT_BUNDLE_DIR.to_string()
                        } else {
                            answer.to_string()
                        })
                    },
                )?;
            }
            "release" => {
                selected.release = Some(ask.ask(out, "Release tag", &|answer| {
                    crate::release::check_tag(answer)
                        .map(|()| answer.to_string())
                        .map_err(|e| e.to_string())
                })?);
            }
            _ => {
                // The same rule as parse_install for --rollback --force.
                if selected.force {
                    return Err(CoorError::Usage(
                        "rollback and --force do not go together".into(),
                    ));
                }
                selected.rollback = true;
            }
        }
    }

    let api_base = cf_api::base_url(env)?;
    if !selected.dry_run {
        let action = if selected.rollback {
            "rollback to previous version".to_string()
        } else if let Some(tag) = &selected.release {
            format!("deploy release {tag}")
        } else {
            format!("deploy bundle {}", selected.bundle)
        };
        let rows = vec![
            (
                "account",
                format!("{} ({})", account.name, account.account_id),
            ),
            ("worker", selected.name.clone()),
            ("action", action),
            ("settings folder", home.display().to_string()),
            (
                "force",
                if selected.force { "yes" } else { "no" }.to_string(),
            ),
            ("API address", api_base.clone()),
        ];
        if !ask.confirm(out, "coor install:", &rows)? {
            say(out, "install: not confirmed; nothing changed")?;
            return Ok(EXIT_FAILURE);
        }
    }

    super::execute(&selected, account, &home, &api_base, out, diag)?;
    Ok(0)
}
