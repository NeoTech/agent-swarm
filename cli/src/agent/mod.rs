//! The `coor agent` command group of NeoTech/agent-swarm#328: `init` (#329); `run` (#330) and `service` (#331) build on the shared folder layout and agent.env.

use std::io::{Read, Write};

use crate::error::CoorError;

mod broker;
pub mod env_file;
pub mod extras;
pub mod git;
pub mod init;
pub mod init_args;
pub mod layout;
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
pub(crate) mod token_file;

// The loop of #330 runs on Unix only: it needs process groups and SIGTERM.
#[cfg(unix)]
mod beat;
#[cfg(unix)]
pub mod holds;
#[cfg(unix)]
mod listen;
#[cfg(unix)]
pub mod prompt;
#[cfg(unix)]
pub mod record;
#[cfg(unix)]
mod round;
#[cfg(unix)]
pub mod run;
#[cfg(unix)]
mod session;
#[cfg(unix)]
pub(crate) mod signals;

pub const USAGE: &str = "\
Usage: coor agent <command> [args]

Commands:
  init <name>  make or check the folder of a headless agent (--help for options)
  run <name>   run the loop of the agent: one headless session for each round
  service      install|check|remove <name>|--all: keep the loop running as a
               systemd user unit or a launchd agent (--help for options)
  soak <name>  check that the agent ran the last 24 h with no manual step;
               more names and --need-tool check a set (--help for options)

coor agent init, run and service are not supported on Windows; soak only
reads files and works on each system.
";

/// The refusal on a system without systemd or launchd (decision in
/// docs/decisions/329-agent-init.md).
pub const WINDOWS_REFUSAL: &str = "coor agent is not supported on Windows: the agent loop and its service need systemd (Linux) or launchd (macOS); use WSL";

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
            service::run(&args, env, out)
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
