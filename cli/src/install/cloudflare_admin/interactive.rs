//! The `--interactive` flow of `coor admin cloudflare` (NeoTech/agent-swarm#498).

use std::io::Write;

use super::super::args::{is_worker_name, DEFAULT_WORKER_NAME};
use super::super::cf_api;
use super::options::{Action, Options};
use super::store::Store;
use super::{execute, say};
use crate::error::{CoorError, EXIT_FAILURE};
use crate::prompt_ui::Prompter;
use crate::settings::{self, Overrides};

fn action_word(action: Action) -> &'static str {
    match action {
        Action::Init => "init",
        Action::Rotate => "rotate",
        Action::Teardown => "teardown",
        Action::Status => "status",
    }
}

fn pick_store_account(
    store: &Store,
    wanted: Option<&str>,
    init: bool,
    ask: &mut Prompter,
    out: &mut dyn Write,
) -> Result<String, CoorError> {
    if wanted.is_some() {
        return store.select(wanted, init);
    }
    let mut names: Vec<&str> = store
        .entries
        .iter()
        .filter(|entry| init || !entry.bootstrap())
        .map(|entry| entry.name.as_str())
        .collect();
    names.sort_unstable();
    names.dedup();
    if names.len() <= 1 {
        return store.select(None, init);
    }
    ask.choose(out, "Cloudflare account", &names)
}

/// Ask only for omitted options, show a summary without tokens, confirm before mutating, and run.
pub fn run(
    mut options: Options,
    env: &dyn Fn(&str) -> Option<String>,
    ask: &mut Prompter,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    if !options.action_given {
        let allowed = options.allowed_actions();
        options.action = match allowed.as_slice() {
            [only] => *only,
            _ => {
                let words: Vec<&str> = allowed.iter().map(|a| action_word(*a)).collect();
                let picked = ask.choose(out, "Cloudflare action", &words)?;
                allowed
                    .into_iter()
                    .find(|a| action_word(*a) == picked)
                    .unwrap_or(Action::Status)
            }
        };
    }

    let home = settings::home_dir(
        &Overrides {
            home: options.home.clone(),
            ..Overrides::default()
        },
        env,
    )?;
    // Read-only load first so we do not hold the lock while waiting for input.
    let store = Store::load(&home, false, diag)?;
    let account_name = pick_store_account(
        &store,
        options.account.as_deref(),
        options.action == Action::Init,
        ask,
        out,
    )?;
    options.account = Some(account_name.clone());

    if options.action == Action::Init && !options.revoke_given {
        let boot = store.index(&account_name, true);
        let deploy = store.index(&account_name, false);
        let needs_new = deploy
            .map(|i| store.entries[i].kind.as_deref() != Some("deploy"))
            .unwrap_or(true);
        if boot.is_some() || needs_new {
            let revoke = ask.ask(
                out,
                "Revoke bootstrap token after init? [yes|no] (empty for no)",
                &|answer| match answer.to_ascii_lowercase().as_str() {
                    "y" | "yes" => Ok(true),
                    "n" | "no" | "" => Ok(false),
                    _ => Err("type yes or no".into()),
                },
            )?;
            options.revoke_bootstrap = revoke;
        }
    }

    if matches!(options.action, Action::Teardown | Action::Status) && !options.name_given {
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

    // The name check of the flags ran against the name known then. A Worker name
    // asked here, or an action picked here, needs the check again (#505 review).
    options.confirmed = options.action == Action::Teardown
        && options.confirmation.as_deref() == Some(options.worker.as_str());
    if options.action == Action::Teardown && !options.confirmed {
        let expected_worker = options.worker.clone();
        let typed = ask.ask(
            out,
            &format!("Type the Worker name '{expected_worker}' to confirm teardown"),
            &|answer| {
                if answer == expected_worker {
                    Ok(answer.to_string())
                } else {
                    Err(format!("type '{expected_worker}' exactly"))
                }
            },
        )?;
        options.confirmed = typed == options.worker;
    }

    if !options.dry
        && matches!(
            options.action,
            Action::Init | Action::Rotate | Action::Teardown
        )
    {
        let word = action_word(options.action);
        let mut rows = vec![
            ("action", word.to_string()),
            ("account", account_name.clone()),
            ("settings folder", home.display().to_string()),
        ];
        if options.action == Action::Teardown {
            rows.push(("worker", options.worker.clone()));
        }
        if options.action == Action::Init {
            rows.push((
                "revoke bootstrap",
                if options.revoke_bootstrap {
                    "yes"
                } else {
                    "no"
                }
                .to_string(),
            ));
        }
        let question = if options.action == Action::Teardown {
            "Delete this Worker?"
        } else {
            "Write these settings?"
        };
        if !ask.confirm_as(
            out,
            &format!("coor admin cloudflare {word}:"),
            &rows,
            question,
        )? {
            say(out, "admin cloudflare: not confirmed; nothing changed")?;
            return Ok(EXIT_FAILURE);
        }
    }

    drop(store);
    let write = !options.dry && matches!(options.action, Action::Init | Action::Rotate);
    let mut store = Store::load(&home, write, diag)?;
    let base = cf_api::base_url(env)?;
    execute(&mut store, &account_name, &options, &base, out)?;
    Ok(0)
}
