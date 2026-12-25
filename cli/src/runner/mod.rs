//! `coor runner`: ephemeral GitHub Actions runners through the broker (NeoTech/agent-swarm#304; docs/decisions/304-runner-enrolment.md, section 13; docs/protocol.md, section 31).

use std::io::Write;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::args::SETTINGS_USAGE;
use crate::credentials::{self, Token};
use crate::error::CoorError;
use crate::http::Client;
use crate::settings::{self, Settings};

mod admin;
mod broker;
mod checks;
#[cfg(test)]
mod fakes;
mod github;
mod host;
mod interactive;
mod label_work;
mod launch;
mod parse;
mod receive;
#[cfg(test)]
mod remove_tests;
mod seal;
mod serve;
mod show;
mod store;
#[cfg(test)]
pub(crate) mod tests;
mod workflows;
#[cfg(test)]
mod workflows_tests;

use broker::Broker;
use parse::Args;
use serve::{say, Maker, Memory};
use store::{is_fingerprint, Store};

/// The label that the creating agent always adds, so no channel setting has it.
const SELF_HOSTED: &str = "self-hosted";
const FEATURE: &str = "runners";
/// The wait of `remove` and `labels` for the creating agent. `serve` looks each 15 seconds.
const PATIENCE: Duration = Duration::from_secs(90);

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

/// One loaded command.
struct Context<'a> {
    args: Args,
    settings: Settings,
    store: Store,
    env: Env<'a>,
}

impl Context<'_> {
    /// The client with the token of this agent.
    fn agent(&self) -> Result<Client, CoorError> {
        let token = credentials::load_channel(
            &self.settings.home,
            &self.settings.channel,
            &self.settings.endpoint,
        )?;
        Ok(self.client(&token))
    }

    /// The client with the admin credential of this settings folder.
    fn admin(&self) -> Result<Client, CoorError> {
        let token = credentials::load_admin(
            &self.settings.home,
            &self.settings.channel,
            &self.settings.endpoint,
        )?;
        Ok(self.client(&token))
    }

    /// The client for an operation of each role. A folder with the admin secret only uses that.
    fn any(&self) -> Result<Client, CoorError> {
        if credentials::has_only_admin_secret(&self.settings.home) {
            self.admin()
        } else {
            self.agent()
        }
    }

    fn client(&self, token: &Token) -> Client {
        Client::new(&self.settings.endpoint, &self.settings.channel, token)
    }

    fn agent_id(&self) -> Result<&str, CoorError> {
        self.settings
            .agent_id
            .as_deref()
            .ok_or_else(|| CoorError::Config("no agent_id in the coor settings".into()))
    }

    fn fingerprint(&self, option: &str) -> Result<String, CoorError> {
        let print = self.args.needed(option)?.to_ascii_lowercase();
        if is_fingerprint(&print) {
            Ok(print)
        } else {
            Err(CoorError::Usage(format!(
                "--{option} needs the 64 hex characters of coor runner key"
            )))
        }
    }
}

/// Run `coor runner`. The text goes to stdout; the lines of a long command go to `diag`.
pub fn run(args: &[String], env: Env, diag: &mut dyn Write) -> Result<String, CoorError> {
    let Some(args) = parse::parse(args)? else {
        return Ok(format!("{}\n{SETTINGS_USAGE}", parse::USAGE));
    };
    if args.has("interactive") {
        return Err(crate::prompt_ui::no_terminal(&format!(
            "coor runner {}",
            args.command
        )));
    }
    let settings = settings::load(&args.overrides, env)?;
    let context = Context {
        store: Store::new(&settings.home, &settings.channel),
        args,
        settings,
        env,
    };
    run_parsed(context, diag)
}

pub use interactive::run_with_io;

fn run_parsed(context: Context, diag: &mut dyn Write) -> Result<String, CoorError> {
    // A local command needs no broker.
    match context.args.command {
        "token" => return token(&context),
        "key" => return Ok(format!("{}\n", context.store.key_or_new()?.fingerprint())),
        "pin" => return pin(&context),
        _ => {}
    }
    crate::features::require_on(&context.settings.endpoint, FEATURE)?;
    match context.args.command {
        "enrol" => host::enrol(&context),
        "add" => host::add(&context, diag),
        "unenrol" => {
            context.agent()?.call(json!({"op": "unenrol"}))?;
            Ok("The approval of this host and its runners ended.\n".into())
        }
        "config" => admin::config(&context, diag),
        "approve" => admin::approve(&context),
        "grant" => admin::grant(&context),
        "revoke" => admin::revoke(&context),
        "labels" => labels(&context, diag),
        "remove" => remove(&context, diag),
        "serve" => serve_loop(&context, diag),
        _ => list(&context, diag),
    }
}

/// Store the GitHub token of the creating agent. It comes from a hidden prompt, never from an argument.
fn token(context: &Context) -> Result<String, CoorError> {
    let value =
        rpassword::prompt_password("Fine-grained GitHub token (hidden): ").map_err(|_| {
            CoorError::Io("cannot read a hidden prompt; use an interactive terminal".into())
        })?;
    let settings = &context.settings;
    credentials::store_runner(&settings.home, &settings.channel, value.trim())?;
    Ok(format!(
        "The GitHub token for {} is in the credentials file. It goes to GitHub only.\n",
        settings.channel.as_str()
    ))
}

fn pin(context: &Context) -> Result<String, CoorError> {
    let (host, print) = (host_name(context)?, context.fingerprint("fingerprint")?);
    let text = format!("This agent trusts the key {print} of {host}.\n");
    context
        .store
        .change_pins(|pins| drop(pins.hosts.insert(host, print)))?;
    Ok(text)
}

fn host_name(context: &Context) -> Result<String, CoorError> {
    let name = &context.args.name;
    if crate::message::is_agent_id(name) {
        Ok(name.clone())
    } else {
        Err(CoorError::Usage("the host must be an agent id".into()))
    }
}

/// When this settings folder has the GitHub token, do the waiting work now.
/// Its error is one line: the order itself is safe in the broker.
fn work_here(context: &Context, diag: &mut dyn Write) {
    let result = (|| {
        let channel = &context.settings.channel;
        if credentials::load_runner(&context.settings.home, channel)?.is_none() {
            return Ok(());
        }
        // A serve that runs has the lock, and it does the work.
        let Some(_lock) = context.store.lock("serve.lock", false)? else {
            return Ok(());
        };
        with_maker(context, |maker| maker.pass(&mut Memory::default(), diag))
    })();
    if let Err(err) = result {
        say(diag, &err.to_string());
    }
}

fn with_maker<T>(
    context: &Context,
    work: impl FnOnce(&Maker) -> Result<T, CoorError>,
) -> Result<T, CoorError> {
    let channel = &context.settings.channel;
    let token = credentials::load_runner(&context.settings.home, channel)?.ok_or_else(|| {
        CoorError::Config(
            "no GitHub token here: run coor runner token on the creating agent".into(),
        )
    })?;
    let wire = github::Https::new(channel, &token, context.env)?;
    let client = context.agent()?;
    work(&Maker {
        broker: &client,
        github: github::GitHub { wire: &wire },
        channel,
        store: &context.store,
        key: context.store.key_or_new()?,
    })
}

/// Ask again and again until `look` has an answer or the time is over.
fn wait_for<T>(
    mut look: impl FnMut() -> Result<Option<T>, CoorError>,
) -> Result<Option<T>, CoorError> {
    let end = Instant::now() + PATIENCE;
    loop {
        match look() {
            Ok(Some(found)) => return Ok(Some(found)),
            Ok(None) => {}
            Err(err) if err.is_transient() => {}
            Err(err) => return Err(err),
        }
        if Instant::now() >= end {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn labels(context: &Context, diag: &mut dyn Write) -> Result<String, CoorError> {
    let args = &context.args;
    let mut given = ["add", "remove", "set"]
        .into_iter()
        .filter(|option| args.has(option));
    let (Some(change), None) = (given.next(), given.next()) else {
        return Err(CoorError::Usage(
            "coor runner labels needs one of --add, --remove and --set; --interactive asks for it on a terminal".into(),
        ));
    };
    let labels = args.list(change)?.unwrap_or_default();
    if labels.is_empty() && change != "set" {
        return Err(CoorError::Usage(format!(
            "--{change} needs one label or more"
        )));
    }
    let admin = context.admin()?;
    let order = admin
        .call(json!({"op": "labels", "runner": args.name, "change": change, "labels": labels}))?;
    let id = order["id"].as_str().unwrap_or_default().to_string();
    work_here(context, diag);
    let ended = wait_for(|| {
        let row: broker::Changed =
            broker::read(admin.call(json!({"op": "label_status", "id": id}))?)?;
        Ok(matches!(row.state.as_str(), "done" | "failed").then_some(row))
    })?;
    let Some(row) = ended else {
        return Err(CoorError::Transport(
            "the creating agent did not change the labels yet: coor runner serve must run there; the order ends 15 minutes after its start".into(),
        ));
    };
    if row.state == "failed" {
        return Err(CoorError::Config(show::label_failure(&args.name, &row)));
    }
    Ok(show::label_change(&args.name, &row))
}

fn remove(context: &Context, diag: &mut dyn Write) -> Result<String, CoorError> {
    let client = context.any()?;
    remove_with(&client, &context.args.name, || work_here(context, diag))
}

/// End the runner, do the waiting `work`, and wait until GitHub has no such runner.
/// A repeated `remove` changes nothing and gives the row of this one runner. The
/// list has the newest rows only, so a missing row there proves nothing.
fn remove_with(broker: &dyn Broker, name: &str, work: impl FnOnce()) -> Result<String, CoorError> {
    let ask = || -> Result<broker::Row, CoorError> {
        broker::read(broker.call(json!({"op": "remove", "name": name}))?)
    };
    ask()?;
    work();
    let clean = wait_for(|| Ok(ask()?.clean.then_some(())))?;
    Ok(match clean {
        Some(()) => format!("{name} is removed, also on GitHub.\n"),
        None => format!("{name} ended. The creating agent did not delete it on GitHub yet.\n"),
    })
}

fn list(context: &Context, diag: &mut dyn Write) -> Result<String, CoorError> {
    work_here(context, diag);
    let client = context.any()?;
    if context.args.has("json") {
        return Ok(format!("{}\n", client.call(json!({"op": "list"}))?));
    }
    Ok(show::list(&broker::list(&client)?))
}

#[cfg(unix)]
fn stop_requested() -> bool {
    crate::agent::signals::requested()
}

#[cfg(not(unix))]
fn stop_requested() -> bool {
    false
}

fn catch_signals() {
    #[cfg(unix)]
    crate::agent::signals::install();
}

fn serve_loop(context: &Context, diag: &mut dyn Write) -> Result<String, CoorError> {
    let once = context.args.has("once");
    let interval = context.args.number("interval")?.unwrap_or(15);
    if !(5..=300).contains(&interval) {
        return Err(CoorError::Usage("--interval needs 5 to 300 seconds".into()));
    }
    let Some(_lock) = context.store.lock("serve.lock", false)? else {
        return Err(CoorError::Config(
            "coor runner serve runs already for this channel".into(),
        ));
    };
    with_maker(context, |maker| {
        let mut memory = Memory::default();
        if once {
            return maker.pass(&mut memory, diag);
        }
        catch_signals();
        let print = maker.key.fingerprint();
        say(diag, &format!("the key of this agent: {print}"));
        while !stop_requested() {
            match maker.pass(&mut memory, diag) {
                Ok(()) => {}
                Err(err) if err.is_transient() => say(diag, &format!("{err}; trying again")),
                Err(err) => return Err(err),
            }
            let end = Instant::now() + Duration::from_secs(interval);
            while Instant::now() < end && !stop_requested() {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        Ok(())
    })?;
    Ok(String::new())
}
