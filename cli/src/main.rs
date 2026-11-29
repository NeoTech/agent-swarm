//! coor binary entry point: dispatches the parsed command line; subcommand plan from NeoTech/agent-swarm#11 (Research 3/7).

use std::process::ExitCode;

use coor::command::{self, Command};

/// Exit code for a command line that was refused.
const EXIT_USAGE: u8 = 2;
/// Exit code for a subcommand that is not implemented yet.
const EXIT_NOT_IMPLEMENTED: u8 = 3;

fn main() -> ExitCode {
    match command::parse(std::env::args().skip(1)) {
        Ok(Command::Help) => {
            print!("{}", command::help_text());
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            println!(
                "coor {} (protocol {})",
                env!("CARGO_PKG_VERSION"),
                coor::PROTOCOL_VERSION
            );
            ExitCode::SUCCESS
        }
        Ok(Command::Planned { name, .. }) => {
            eprintln!(
                "coor {}: not implemented yet (see {})",
                name.word(),
                name.issue()
            );
            ExitCode::from(EXIT_NOT_IMPLEMENTED)
        }
        Err(err) => {
            eprintln!("coor: {err}");
            ExitCode::from(EXIT_USAGE)
        }
    }
}
