//! coor binary entry point: dispatches the parsed command line; subcommand plan from NeoTech/agent-swarm#11 (Research 3/7).

use std::io::{Read, Write};
use std::process::ExitCode;

use coor::command::{self, Command, Subcommand};
use coor::error::{CoorError, EXIT_USAGE};
use coor::issue_source::{Source, ENV_GH};
use coor::lease::LeaseOptions;
use coor::lease_args::{self, LeaseAction};
use coor::monitor::MonitorOptions;
use coor::next::NextOptions;
use coor::pick::Filter;
use coor::pick_rules::PickRules;
use coor::send::SendOptions;
use coor::skill::{Installed, SkillAction};
use coor::{
    args, credentials, doctor, install, join, lease, login, monitor, next, next_args, repo_prune,
    send, settings, skill, who,
};

mod multi_monitor;

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

/// Print a text to stdout. A closed stdout is not a reason to panic.
fn show(text: &str) -> ExitCode {
    let mut out = coor::shown::stdout();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn run_monitor(words: &[String]) -> Result<ExitCode, CoorError> {
    let parsed = args::parse_monitor(words)?;
    if parsed.help {
        return Ok(show(&format!(
            "{}{}\n{}",
            args::MONITOR_USAGE,
            coor::jq::MONITOR_JQ_USAGE,
            args::SETTINGS_USAGE
        )));
    }
    let mut settings = settings::load_monitors(&parsed.overrides, &parsed.channels, &env)?;
    let options = MonitorOptions {
        limit: parsed.once.then_some(1),
        all: parsed.all,
        from: parsed.from,
        max_backlog: parsed.max_backlog,
        jq: parsed.jq,
        release_on_hold: parsed.release_on_hold,
        ..MonitorOptions::default()
    };
    if settings.len() == 1 {
        let settings = settings.remove(0);
        let token =
            credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
        let mut out = coor::shown::stdout();
        let mut diag = coor::shown::stderr();
        monitor::run(&settings, &token, &options, &mut out, &mut diag)?;
    } else {
        return multi_monitor::run(settings, &options);
    }
    Ok(ExitCode::SUCCESS)
}

fn run_send(words: &[String]) -> Result<ExitCode, CoorError> {
    let parsed = args::parse_send(words)?;
    if parsed.help {
        return Ok(show(&format!(
            "{}\n{}",
            args::SEND_USAGE,
            args::SETTINGS_USAGE
        )));
    }
    let mut options = SendOptions::new(parsed.to.as_deref().unwrap_or("all"), &parsed.message);
    options.nonce = parsed.nonce;
    options.notify = parsed.notify;
    if !parsed.flush {
        send::check(&options)?;
    }
    let settings = settings::load(&parsed.overrides, &env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let mut out = coor::shown::stdout();
    if parsed.flush {
        coor::outbox::flush(&settings, &token, &mut out)?;
    } else {
        send::run(&settings, &token, &options, &mut out)?;
        if parsed.direct {
            // Issue #463: the send continues; only a note says that no wrap types the line.
            send::direct_note(&settings, &token, &options.to, &mut coor::shown::stderr());
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn run_skill(words: &[String]) -> Result<ExitCode, CoorError> {
    match skill::parse(words)? {
        SkillAction::Help => Ok(show(skill::SKILL_USAGE)),
        SkillAction::Show => Ok(show(&skill::skill_text())),
        SkillAction::Install { folder, force } => {
            let line = match skill::install(&folder, force)? {
                Installed::Written(path) => format!("wrote {}\n", path.display()),
                Installed::Replaced(path) => format!("replaced {}\n", path.display()),
                Installed::Unchanged(path) => format!("{} is up to date\n", path.display()),
            };
            Ok(show(&line))
        }
    }
}

fn run_lease(words: &[String]) -> Result<ExitCode, CoorError> {
    let parsed = lease_args::parse_lease(words)?;
    if parsed.action == LeaseAction::Help {
        return Ok(show(&format!(
            "{}\n{}",
            lease_args::LEASE_USAGE,
            args::SETTINGS_USAGE
        )));
    }
    let settings = settings::load(&parsed.overrides, &env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let mut out = coor::shown::stdout();
    let mut diag = coor::shown::stderr();
    lease::run(
        &settings,
        &token,
        &parsed.action,
        &LeaseOptions::default(),
        &mut out,
        &mut diag,
    )?;
    Ok(ExitCode::SUCCESS)
}

fn run_next(words: &[String]) -> Result<ExitCode, CoorError> {
    let parsed = next_args::parse_next(words)?;
    if parsed.help {
        return Ok(show(&format!(
            "{}\n{}",
            next_args::NEXT_USAGE,
            args::SETTINGS_USAGE
        )));
    }
    let rules = match &parsed.rules {
        None => PickRules::builtin()?,
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|err| {
                CoorError::Config(format!(
                    "cannot read the Pick order file {}: {err}",
                    path.display()
                ))
            })?;
            PickRules::parse(&text)?
        }
    };
    if let Some(lane) = parsed
        .lane
        .as_deref()
        .filter(|lane| rules.lane(lane).is_none())
    {
        return Err(CoorError::Usage(format!(
            "the Pick order has no lane '{lane}'; run 'coor next --help'"
        )));
    }
    let settings = settings::load(&parsed.overrides, &env)?;
    let options = NextOptions {
        filter: Filter {
            lane: parsed.lane,
            effort: parsed.effort,
        },
        source: Source::select(
            parsed.issues.as_deref(),
            env(ENV_GH),
            settings.channel.as_str(),
        ),
        dry_run: parsed.dry_run,
        nonce: parsed.nonce,
        now: next::system_now(),
        attempts: 3,
        retry_wait: std::time::Duration::from_millis(500),
    };
    let mut out = coor::shown::stdout();
    let mut diag = coor::shown::stderr();
    if let Some(jq) = coor::jq::compile_option(parsed.jq.as_deref())? {
        // #393: filter the line of the dry run; its exit code (5: no free issue) stays.
        let mut line = Vec::new();
        let result = next::dry_run(&rules, &options, &mut line, &mut diag);
        let text = jq.render_lines(&String::from_utf8_lossy(&line))?;
        out.write_all(text.as_bytes())
            .and_then(|()| out.flush())
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))?;
        result?;
    } else if options.dry_run {
        // A dry run reads no token and calls no broker.
        next::dry_run(&rules, &options, &mut out, &mut diag)?;
    } else {
        let token =
            credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
        next::run(&settings, &token, &rules, &options, &mut out, &mut diag)?;
    }
    Ok(ExitCode::SUCCESS)
}

fn run_admin(
    words: &[String],
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    if words.first().is_some_and(|s| s == "queue") {
        let text = coor::queue::run(&words[1..], &env)?;
        return out
            .write_all(text.as_bytes())
            .and_then(|()| out.flush())
            .map(|()| 0)
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")));
    }
    install::cloudflare_admin::run_with_io(words, &env, stdin, out, diag)
}

/// Install a checked release over this executable (`coor update-order`, #274).
fn install_release(tag: &str) -> Result<(), CoorError> {
    let executable =
        std::env::current_exe().map_err(|_| CoorError::Io("cannot find this executable".into()))?;
    coor::release::install_asset(tag, &executable, coor::release::Asset::Update)
}

/// Run a command with the one stdin reader (its lock is held), stdout and
/// stderr. A command must not open a second stdin reader (#497, #496).
fn with_io(
    run: impl FnOnce(&mut dyn Read, &mut dyn Write, &mut dyn Write) -> Result<u8, CoorError>,
) -> Result<ExitCode, CoorError> {
    let (mut stdin, mut stdout) = (std::io::stdin().lock(), coor::shown::stdout());
    run(&mut stdin, &mut stdout, &mut coor::shown::stderr()).map(ExitCode::from)
}

/// Run a subcommand and turn its error into one stderr line and an exit code.
fn finish(name: Subcommand, result: Result<ExitCode, CoorError>) -> ExitCode {
    match result {
        Ok(code) => code,
        Err(err) => {
            eprintln!("coor {}: {err}", name.word());
            ExitCode::from(err.exit_code())
        }
    }
}

fn main() -> ExitCode {
    match command::parse(std::env::args().skip(1)) {
        Ok(Command::Help) => show(&command::help_text()),
        Ok(Command::AgentHelp) => show(command::AGENT_REFERENCE),
        Ok(Command::Version) => show(&format!(
            "coor {} (protocol {})\n",
            coor::VERSION,
            coor::PROTOCOL_VERSION
        )),
        // #399: a headless session runs only the round subcommands with the
        // settings folder of its agent.
        Ok(Command::Sub { name, args }) => match coor::session_guard::refusal(name, &args, &env) {
            Some(why) => finish(name, Err(CoorError::Usage(why))),
            None => run_sub(name, args),
        },
        Err(err) => {
            eprintln!("coor: {err}");
            ExitCode::from(EXIT_USAGE)
        }
    }
}

/// Run one subcommand.
fn run_sub(name: Subcommand, args: Vec<String>) -> ExitCode {
    match name {
        Subcommand::Job => finish(name, coor::job::run(&args, &env).map(ExitCode::from)),
        Subcommand::Join => finish(name, with_io(|i, o, e| join::run(&args, &env, i, o, e))),
        Subcommand::Login => finish(
            name,
            login::run(&args, &env, &mut coor::shown::stderr()).map(|text| show(&text)),
        ),
        Subcommand::SelfUpdate => finish(
            name,
            coor::release::self_update(&args, &env).map(|()| ExitCode::SUCCESS),
        ),
        Subcommand::Queue => finish(name, coor::queue::run(&args, &env).map(|text| show(&text))),
        Subcommand::Recovery => finish(
            name,
            coor::recovery::run(&args, &env).map(|text| show(&text)),
        ),
        Subcommand::Backup => finish(name, coor::backup::run(&args, &env).map(|text| show(&text))),
        Subcommand::Who => finish(name, who::run(&args, &env).map(|text| show(&text))),
        Subcommand::Whoami => finish(
            name,
            coor::whoami::run(&args, &env, &mut coor::shown::stderr()).map(|text| show(&text)),
        ),
        Subcommand::Notes => finish(name, coor::notes::run(&args, &env).map(|text| show(&text))),
        Subcommand::Process => finish(
            name,
            coor::process::run(&args, &env).map(|text| show(&text)),
        ),
        Subcommand::Council => finish(
            name,
            coor::council::run(&args, &env).map(|text| show(&text)),
        ),
        Subcommand::Runner => finish(
            name,
            with_io(|i, o, e| coor::runner::run_with_io(&args, &env, i, o, e)),
        ),
        Subcommand::Status => finish(name, coor::status::run(&args, &env).map(|text| show(&text))),
        Subcommand::Metrics => finish(
            name,
            coor::host_poll::run(&args, &env).map(|text| show(&text)),
        ),
        Subcommand::Churn => finish(name, coor::churn::run(&args, &env).map(|text| show(&text))),
        Subcommand::Digest => finish(name, coor::digest::run(&args, &env).map(|text| show(&text))),
        Subcommand::Kinds => finish(name, coor::kinds::run(&args).map(|text| show(&text))),
        Subcommand::Repo => finish(name, with_io(|_, o, _| repo_prune::run(&args, &env, o))),
        Subcommand::Doctor => finish(
            name,
            doctor::run(&args, &env, &mut coor::shown::stderr()).map(|text| show(&text)),
        ),
        Subcommand::Inbox => finish(
            name,
            coor::inbox::run(&args, &env, &mut coor::shown::stdout()).map(|()| ExitCode::SUCCESS),
        ),
        Subcommand::Console => {
            #[cfg(feature = "console")]
            let result = coor::console::run(&args, &env).map(|()| ExitCode::SUCCESS);
            #[cfg(not(feature = "console"))]
            let result = Err(CoorError::Usage(
                "build with --features console to use coor console".into(),
            ));
            finish(name, result)
        }
        Subcommand::Wrap => {
            #[cfg(feature = "wrap")]
            let result = coor::wrap::run(&args, &env).map(ExitCode::from);
            #[cfg(not(feature = "wrap"))]
            let result = Err(CoorError::Usage(
                "build with --features wrap to use coor wrap".into(),
            ));
            finish(name, result)
        }
        Subcommand::Channel => {
            #[cfg(feature = "wrap")]
            let result = coor::wrap::channel::run(&args).map(ExitCode::from);
            #[cfg(not(feature = "wrap"))]
            let result = Err(CoorError::Usage(
                "build with --features wrap to use coor channel".into(),
            ));
            finish(name, result)
        }
        Subcommand::Monitor => finish(name, run_monitor(&args)),
        Subcommand::Send => finish(name, run_send(&args)),
        Subcommand::Lease => finish(name, run_lease(&args)),
        Subcommand::Next => finish(name, run_next(&args)),
        Subcommand::Install => finish(
            name,
            with_io(|i, o, e| install::run_with_io(&args, &env, i, o, e)),
        ),
        Subcommand::Profile => finish(
            name,
            coor::profile::run(&args, &env, &mut coor::shown::stdout(), false)
                .map(|()| ExitCode::SUCCESS),
        ),
        Subcommand::Admin => finish(name, with_io(|i, o, e| run_admin(&args, i, o, e))),
        Subcommand::Bridge => finish(
            name,
            coor::bridge::run(
                &args,
                &env,
                &mut coor::shown::stdout(),
                &mut coor::shown::stderr(),
            )
            .map(|()| ExitCode::SUCCESS),
        ),
        Subcommand::Preflight => {
            finish(name, coor::preflight::run(&args, &env).map(ExitCode::from))
        }
        Subcommand::Model => finish(
            name,
            coor::model::run(&args, &env, &mut coor::shown::stdout()).map(ExitCode::from),
        ),
        Subcommand::UpdateOrder => finish(
            name,
            coor::update_order::run(&args, &env, &install_release).map(ExitCode::from),
        ),
        Subcommand::Skill => finish(name, run_skill(&args)),
        Subcommand::Agent => finish(
            name,
            with_io(|i, o, e| coor::agent::run(&args, &env, i, o, e)),
        ),
        Subcommand::Token => finish(
            name,
            with_io(|i, o, _| coor::token::run_with_io(&args, &env, i, o)),
        ),
    }
}
