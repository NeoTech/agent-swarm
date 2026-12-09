//! The coor subcommands of a headless session (NeoTech/agent-swarm#399): the round set, and the refusal of each other subcommand with the settings folder of the session; the round set comes from section 9 of the coor skill and the list in the issue.

use std::path::Path;

use crate::command::Subcommand;
use crate::settings::{self, Overrides};

/// The variable that `coor agent run` sets for each session: the settings
/// folder (COOR_HOME) of the agent.
pub const ENV_SESSION_HOME: &str = "COOR_SESSION_HOME";

/// The subcommands that one round needs. A headless session cannot run the
/// other subcommands with the settings folder of its agent.
pub const ROUND: [Subcommand; 11] = [
    Subcommand::Send,
    Subcommand::Who,
    Subcommand::Lease,
    Subcommand::Queue,
    Subcommand::Next,
    Subcommand::Status,
    Subcommand::Inbox,
    Subcommand::Notes,
    Subcommand::Digest,
    Subcommand::Doctor,
    Subcommand::Preflight,
];

/// The one `coor skill` action of a round: `show` reads the skill.
/// `coor skill install` writes a process file and is refused.
pub const SKILL_READ: &str = "show";

/// True when a round may run the subcommand with these arguments.
pub fn allowed(sub: Subcommand, args: &[String]) -> bool {
    ROUND.contains(&sub)
        || (sub == Subcommand::Skill && args.first().map(String::as_str) == Some(SKILL_READ))
}

/// The value of `--home` before a `--` word, if the arguments have one.
fn home_flag(args: &[String]) -> Option<String> {
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word == "--" {
            return None;
        }
        if word == "--home" {
            return words.next().cloned();
        }
        if let Some(value) = word.strip_prefix("--home=") {
            return Some(value.to_string());
        }
    }
    None
}

/// True when two paths name the same folder. A path that cannot be resolved
/// is compared as it is written.
fn same_folder(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The refusal of a subcommand in a headless session, or `None`. A command
/// that uses a different settings folder (a test with its own COOR_HOME, a
/// `coor job run` folder) is not refused. When coor cannot find the folder
/// of the command, it refuses.
pub fn refusal(
    sub: Subcommand,
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    let session = env(ENV_SESSION_HOME).filter(|v| !v.is_empty())?;
    if allowed(sub, args) {
        return None;
    }
    let flags = Overrides {
        home: home_flag(args),
        ..Overrides::default()
    };
    if let Ok(home) = settings::home_dir(&flags, env) {
        if !same_folder(&home, Path::new(&session)) {
            return None;
        }
    }
    let round: Vec<&str> = ROUND.iter().map(|s| s.word()).collect();
    Some(format!(
        "a headless session of coor agent run cannot run 'coor {}' with the settings folder of its agent; \
         it can run: {}, skill {SKILL_READ} (docs/agent.md, 'The tool lists of a session')",
        sub.word(),
        round.join(", ")
    ))
}

#[cfg(test)]
#[path = "session_guard_tests.rs"]
mod tests;
