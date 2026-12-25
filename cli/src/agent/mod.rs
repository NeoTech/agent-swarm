//! The `coor agent` command group of NeoTech/agent-swarm#328: `init` (#329); `run` (#330) and `service` (#331) build on the shared folder layout and agent.env.

use std::io::{Read, Write};

use crate::error::CoorError;

mod broker;
mod config_file;
pub mod env_file;
pub mod extras;
pub mod git;
pub mod init;
pub mod init_args;
pub mod layout;
pub mod list;
mod new;
pub mod new_args;
mod new_checks;
#[cfg(test)]
mod new_tests;
mod new_wrap;
pub mod pace_config;
pub mod run_args;
pub mod service;
pub mod service_args;
mod service_ctl;
mod service_files;
pub mod service_unit;
pub mod soak;
pub mod soak_args;
mod soak_need;
mod soak_report;
mod start;
mod steps;
pub(crate) mod token_file;
pub mod wrap_files;

// The loop of #330 runs on Unix only: it needs process groups and SIGTERM.
#[cfg(unix)]
mod beat;
// The stop word rules have no system call: `coor monitor --release-on-hold` (#528) uses them on each system.
pub mod holds;
#[cfg(unix)]
mod leases;
#[cfg(unix)]
mod listen;
#[cfg(unix)]
mod loop_lock;
#[cfg(unix)]
mod pause_file;
#[cfg(unix)]
pub mod prompt;
#[cfg(unix)]
pub mod record;
#[cfg(unix)]
mod record_loop;
#[cfg(unix)]
mod record_owed;
#[cfg(unix)]
mod record_release;
#[cfg(unix)]
mod round;
#[cfg(unix)]
pub mod run;
#[cfg(unix)]
mod session;
#[cfg(unix)]
pub(crate) mod signals;
#[cfg(unix)]
mod update;

pub const USAGE: &str = "\
Usage: coor agent <command> [args]

Commands:
  new <name>   make, check or repair an agent: --mode wrap (a session in
               coor wrap) or --mode headless (the steps of init); --help
  list         the agents in ~/agents: mode, tool, agent id, service, running
  init <name>  make or check the folder of a headless agent (--help for options)
  run <name>   run the loop of the agent: one headless session for each round
  service      install|check|remove <name>|--all: keep the loop running as a
               systemd user unit or a launchd agent (--help for options)
  soak <name>  check that the agent ran the last 24 h with no manual step;
               more names and --need-tool check a set (--help for options)

coor agent new, init, run and service are not supported on Windows; list and
soak only read files and work on each system.
";

/// The refusal on a system without systemd or launchd (decision in
/// docs/decisions/329-agent-init.md).
pub const WINDOWS_REFUSAL: &str = "coor agent is not supported on Windows: the agent loop and its service need systemd (Linux) or launchd (macOS); use WSL";

/// `coor agent new <name> --interactive` with the prompter of a caller:
/// `coor join --interactive` hands over its stdin reader, so no second
/// reader of stdin waits (#496, #497).
pub(crate) fn new_interactive(
    name: &str,
    env: &dyn Fn(&str) -> Option<String>,
    ask: &mut crate::prompt_ui::Prompter,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    if cfg!(windows) {
        return Err(CoorError::Usage(WINDOWS_REFUSAL.into()));
    }
    let args = new_args::parse_new(&[name.to_string(), "--interactive".into()])?;
    new::run(
        &args,
        env,
        &mut std::io::empty(),
        out,
        diag,
        Some(ask),
        &crate::login::sign_in,
    )
}

/// Run `coor agent`. The answer is the exit code.
pub fn run(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    let show = |out: &mut dyn Write, text: &str| {
        out.write_all(text.as_bytes())
            .map(|()| 0)
            .map_err(|err| CoorError::Io(format!("cannot write the help: {err}")))
    };
    match words.first().map(String::as_str) {
        None | Some("--help" | "-h" | "help") => show(out, USAGE),
        Some("init") => {
            let args = init_args::parse_init(&words[1..])?;
            if args.help {
                return show(out, init_args::INIT_USAGE);
            }
            if cfg!(windows) {
                return Err(CoorError::Usage(WINDOWS_REFUSAL.into()));
            }
            init::run(&args, env, stdin, out, diag)
        }
        Some("new") => {
            let args = new_args::parse_new(&words[1..])?;
            if args.help {
                return show(
                    out,
                    &format!(
                        "{}{}",
                        new_args::NEW_USAGE,
                        crate::prompt_ui::INTERACTIVE_HELP
                    ),
                );
            }
            if cfg!(windows) {
                return Err(CoorError::Usage(WINDOWS_REFUSAL.into()));
            }
            if !args.interactive {
                return new::run(&args, env, stdin, out, diag, None, &crate::login::sign_in);
            }
            if !crate::prompt_ui::on_terminal() {
                return Err(crate::prompt_ui::no_terminal("coor agent new"));
            }
            // The answers come from the stdin reader of main (its lock is
            // held): a second `std::io::stdin()` here would wait for ever.
            // --interactive refuses --token-stdin, so no token needs stdin.
            let mut ask = crate::prompt_ui::Prompter::new(stdin);
            new::run(
                &args,
                env,
                &mut std::io::empty(),
                out,
                diag,
                Some(&mut ask),
                &crate::login::sign_in,
            )
        }
        Some("list") => {
            let args = list::parse_list(&words[1..])?;
            if args.help {
                return show(out, list::LIST_USAGE);
            }
            list::run(&args, env, out)
        }
        Some("run") => {
            let args = run_args::parse_run(&words[1..])?;
            if args.help {
                return show(out, run_args::RUN_USAGE);
            }
            run_loop(&args, env)
        }
        Some("service") => {
            let args = service_args::parse_service(&words[1..])?;
            if args.help {
                return show(out, service_args::SERVICE_USAGE);
            }
            if !args.interactive {
                return service::run(&args, env, out);
            }
            if !crate::prompt_ui::on_terminal() {
                return Err(crate::prompt_ui::no_terminal("coor agent service"));
            }
            let mut ask = crate::prompt_ui::Prompter::new(stdin);
            service::run_interactive(&args, env, &mut ask, out)
        }
        Some("soak") => {
            let args = soak_args::parse_soak(&words[1..])?;
            if args.help {
                return show(out, soak_args::SOAK_USAGE);
            }
            soak::run(&args, env, out)
        }
        Some(word) => Err(CoorError::Usage(format!(
            "unknown agent command '{word}'; run 'coor agent --help'"
        ))),
    }
}

#[cfg(unix)]
fn run_loop(
    args: &run_args::RunArgs,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<u8, CoorError> {
    run::run(args, env)
}

#[cfg(not(unix))]
fn run_loop(_: &run_args::RunArgs, _: &dyn Fn(&str) -> Option<String>) -> Result<u8, CoorError> {
    Err(CoorError::Usage(WINDOWS_REFUSAL.into()))
}

/// `coor agent` with no stdin and no output, for the option tests.
#[cfg(test)]
pub(crate) fn run_quiet(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<u8, CoorError> {
    run(
        words,
        env,
        &mut std::io::empty(),
        &mut Vec::new(),
        &mut Vec::new(),
    )
}
