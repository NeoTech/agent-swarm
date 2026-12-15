//! Cloudflare administration for NeoTech/agent-swarm#40 using the account, token and Worker REST APIs at https://developers.cloudflare.com/api/.

mod api;
mod interactive;
mod lifecycle;
mod options;
mod store;

use std::io::Write;

use super::cf_api::{self, Api, Method};
use super::cf_calls::Target;
use super::say;
use crate::error::CoorError;
use crate::prompt_ui::{self, Prompter};
use crate::settings::{self, Overrides};
use options::{Action, Options};
use store::{Entry, Store};

fn no_bootstrap() -> CoorError {
    CoorError::Config("add a bootstrap entry with API Tokens Write for this account".into())
}

fn target(entry: &Entry, worker: &str) -> Result<Target, CoorError> {
    let account_id = entry
        .account_id
        .as_ref()
        .ok_or_else(|| CoorError::Config("no account id; run init first".into()))?;
    Ok(Target {
        account_id: account_id.to_ascii_lowercase(),
        script: worker.to_owned(),
    })
}

fn plan(
    store: &Store,
    options: &Options,
    deploy: Option<usize>,
    boot: Option<usize>,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let mut calls = Vec::new();
    match options.action {
        Action::Init => {
            let entry = deploy
                .or(boot)
                .map(|i| &store.entries[i])
                .ok_or_else(no_bootstrap)?;
            let needs_new = entry.kind.as_deref() != Some("deploy");
            if needs_new {
                if entry.account_id.is_none() {
                    calls.push((Method::Get, api::ACCOUNTS.into()));
                }
                if entry.candidate.is_none() {
                    calls.push((Method::Get, api::GROUPS.into()));
                    calls.push((Method::Post, api::TOKENS.into()));
                }
                calls.push((Method::Get, api::VERIFY.into()));
            }
            if options.revoke_bootstrap && (boot.is_some() || needs_new) {
                calls.push((Method::Get, api::VERIFY.into()));
                calls.push((Method::Get, api::VERIFY.into()));
                calls.push((Method::Delete, api::token_path("<bootstrap-token-id>")));
            }
        }
        Action::Rotate => {
            let entry = deploy
                .map(|i| &store.entries[i])
                .ok_or_else(|| CoorError::Config("run init first".into()))?;
            if entry.previous_token_id.is_none() {
                let now = super::clock::utc_now();
                if entry.expires_on.as_ref().is_none_or(|expiry| expiry > &now) {
                    calls.push((Method::Get, api::VERIFY.into()));
                }
                if entry.candidate.is_none() {
                    calls.push((Method::Get, api::GROUPS.into()));
                    calls.push((Method::Post, api::TOKENS.into()));
                }
            }
            calls.push((Method::Get, api::VERIFY.into()));
            calls.push((Method::Delete, api::token_path("<previous-token-id>")));
        }
        Action::Teardown | Action::Status => {
            let entry = deploy.map(|i| &store.entries[i]).ok_or_else(no_bootstrap)?;
            let target = target(entry, &options.worker)?;
            if options.action == Action::Teardown {
                calls.push((Method::Delete, target.script_path()));
            } else {
                calls.push((Method::Get, api::VERIFY.into()));
                if boot.is_some() {
                    calls.push((Method::Get, api::VERIFY.into()));
                }
                calls.push((Method::Get, target.scripts_path()));
                calls.push((Method::Get, target.deployments_path()));
                calls.push((Method::Get, target.version_path("<active-version-id>")));
            }
        }
    }
    for (method, path) in calls {
        say(out, &store.redact(&format!("{} {path}", method.word())))?;
    }
    Ok(())
}

fn connect(base: &str, entry: &Entry) -> Result<Api, CoorError> {
    Ok(Api::new(base, &entry.token()?))
}

fn status(
    store: &Store,
    entry: &Entry,
    boot: Option<usize>,
    target: &Target,
    base: &str,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let deploy = connect(base, entry)?;
    let (_, expiry) = api::verify(&deploy)?;
    let (deploy_name, deploy_scope) = if entry.kind.as_deref() == Some("deploy") {
        (format!("coor-{}-deploy", entry.name), api::DEPLOY_SCOPE)
    } else {
        ("name not reported".to_string(), "scope not reported")
    };
    let boot_line = boot
        .map(|index| {
            let (_, expiry) = api::verify(&connect(base, &store.entries[index])?)?;
            Ok::<_, CoorError>(format!(
                "bootstrap credential: {} ({}, expires {})",
                entry.name,
                api::BOOTSTRAP_SCOPE,
                expiry.as_deref().unwrap_or("not reported")
            ))
        })
        .transpose()?;
    let version = api::deployed_version(&deploy, target)?;
    let shown = |line: &str| store.redact(line);
    say(
        out,
        &shown(&format!("account: {} ({})", entry.name, target.account_id)),
    )?;
    say(
        out,
        &shown(&format!(
            "deploy credential: {deploy_name} ({deploy_scope}, expires {})",
            expiry
                .as_deref()
                .or(entry.expires_on.as_deref())
                .unwrap_or("not reported")
        )),
    )?;
    if let Some(line) = boot_line {
        say(out, &shown(&line))?;
    }
    say(
        out,
        &shown(&format!(
            "Worker {} version: {}",
            target.script,
            version.as_deref().unwrap_or("not reported")
        )),
    )
}

pub fn run(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    if words.first().is_some_and(|word| word == "profile") {
        return crate::profile::run(&words[1..], env, out, true);
    }
    if words.first().is_some_and(|word| word == "alias") {
        return crate::alias::run(&words[1..], env, out);
    }
    if words.first().is_some_and(|word| word == "notes") {
        return crate::notes::admin_run(&words[1..], env, out);
    }
    if words.first().is_some_and(|word| word == "audit") {
        return crate::audit::run(&words[1..], env, out);
    }
    if words.first().is_some_and(|word| word == "access") {
        return crate::access::run(&words[1..], env, out);
    }
    if words.first().is_some_and(|word| word == "console") {
        return crate::console_access::run(&words[1..], env, out);
    }
    if words.first().is_some_and(|word| word == "login") {
        return super::admin_login::run(words, env, out, diag);
    }
    let Some(options) = options::parse(words)? else {
        return usage(out);
    };
    if options.interactive {
        return Err(prompt_ui::no_terminal("coor admin cloudflare"));
    }
    let home = settings::home_dir(
        &Overrides {
            home: options.home.clone(),
            ..Overrides::default()
        },
        env,
    )?;
    let write = !options.dry && matches!(options.action, Action::Init | Action::Rotate);
    let mut store = Store::load(&home, write, diag)?;
    let name = store.select(options.account.as_deref(), options.action == Action::Init)?;
    let base = cf_api::base_url(env)?;
    execute(&mut store, &name, &options, &base, out)
}

fn usage(out: &mut dyn Write) -> Result<(), CoorError> {
    say(out, crate::access::USAGE)?;
    say(out, crate::alias::USAGE)?;
    say(out, crate::audit::USAGE)?;
    say(out, crate::console_access::USAGE)?;
    say(out, crate::notes::ADMIN_USAGE)?;
    say(out, crate::profile::USAGE)?;
    say(out, options::USAGE)?;
    say(out, super::login_options::USAGE)
}

pub(super) fn execute(
    store: &mut Store,
    name: &str,
    options: &Options,
    base: &str,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let deploy = store.index(name, false);
    let boot = store.index(name, true);
    if options.dry {
        return plan(store, options, deploy, boot, out);
    }
    match options.action {
        Action::Init => lifecycle::init(store, name, options, base, out),
        Action::Rotate => lifecycle::rotate(store, name, base, out),
        Action::Teardown | Action::Status => {
            let entry = deploy
                .map(|i| &store.entries[i])
                .ok_or_else(|| CoorError::Config("no deploy credential; run init first".into()))?;
            let target = target(entry, &options.worker)?;
            if options.action == Action::Status {
                status(store, entry, boot, &target, base, out)
            } else {
                api::delete_worker(&connect(base, entry)?, &target)?;
                say(out, "Worker deleted")
            }
        }
    }
}

/// Dispatch `coor admin`, reading `--interactive` answers from `stdin`.
pub fn run_with_io(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    stdin: &mut dyn std::io::Read,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    if words.first().is_some_and(|w| w.starts_with('-'))
        && words.iter().any(|w| w == "--interactive")
    {
        if !prompt_ui::on_terminal() {
            return Err(prompt_ui::no_terminal("coor admin"));
        }
        let mut ask = Prompter::new(stdin);
        let with = |group: &str| -> Vec<String> {
            std::iter::once(group.to_string())
                .chain(words.iter().cloned())
                .collect()
        };
        // Ask only when the flags fit both commands (or neither: then the
        // picked command refuses the flag it does not know).
        let fits_cloudflare = options::parse(&with("cloudflare")).is_ok();
        let fits_login = super::login_options::parse(&with("login")).is_ok();
        let group = match (fits_cloudflare, fits_login) {
            (true, false) => "cloudflare".to_string(),
            (false, true) => "login".to_string(),
            _ => ask.choose(out, "Admin setup command", &["cloudflare", "login"])?,
        };
        let next = with(&group);
        return run_with_parsed_prompt(&next, env, &mut ask, out, diag);
    }
    if words.first().is_some_and(|w| w == "login") {
        let Some(opts) = super::login_options::parse(words)? else {
            return say(out, super::login_options::USAGE).map(|()| 0);
        };
        if !opts.interactive {
            return super::admin_login::run(words, env, out, diag).map(|()| 0);
        }
        if !prompt_ui::on_terminal() {
            return Err(prompt_ui::no_terminal("coor admin login"));
        }
        let mut ask = Prompter::new(stdin);
        return super::admin_login::run_interactive(opts, env, &mut ask, out, diag);
    }
    if words.first().is_some_and(|w| w == "cloudflare") {
        let Some(opts) = options::parse(words)? else {
            return usage(out).map(|()| 0);
        };
        if !opts.interactive {
            return run(words, env, out, diag).map(|()| 0);
        }
        if !prompt_ui::on_terminal() {
            return Err(prompt_ui::no_terminal("coor admin cloudflare"));
        }
        let mut ask = Prompter::new(stdin);
        return interactive::run(opts, env, &mut ask, out, diag);
    }
    run(words, env, out, diag).map(|()| 0)
}

pub fn run_with_parsed_prompt(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    ask: &mut Prompter,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    if words.first().is_some_and(|w| w == "login") {
        let Some(opts) = super::login_options::parse(words)? else {
            return say(out, super::login_options::USAGE).map(|()| 0);
        };
        return super::admin_login::run_interactive(opts, env, ask, out, diag);
    }
    let Some(opts) = options::parse(words)? else {
        return usage(out).map(|()| 0);
    };
    interactive::run(opts, env, ask, out, diag)
}
