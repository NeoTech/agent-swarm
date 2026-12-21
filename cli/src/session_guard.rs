//! The coor subcommands of a headless session (NeoTech/agent-swarm#399): the round set, and the refusal of each other subcommand with the settings folder of the session; the round set comes from section 9 of the coor skill and the list in the issue.

use std::path::Path;

use crate::command::Subcommand;
use crate::settings::{self, Overrides};

/// The variable that `coor agent run` sets for each session: the settings
/// folder (COOR_HOME) of the agent.
pub const ENV_SESSION_HOME: &str = "COOR_SESSION_HOME";

/// The subcommands that one round needs. A headless session cannot run the
/// other subcommands with the settings folder of its agent.
pub const ROUND: [Subcommand; 15] = [
    Subcommand::Send,
    Subcommand::Who,
    Subcommand::Lease,
    Subcommand::Queue,
    Subcommand::Next,
    Subcommand::Status,
    Subcommand::Inbox,
    Subcommand::Notes,
    Subcommand::Process,
    Subcommand::Digest,
    Subcommand::Doctor,
    Subcommand::Preflight,
    Subcommand::Council,
    // #424: read-only, so that a skill can say "run coor whoami".
    Subcommand::Whoami,
    // #516: read-only; it reads no broker.
    Subcommand::Kinds,
];

/// The one `coor skill` action of a round: `show` reads the skill.
/// `coor skill install` writes a process file and is refused.
pub const SKILL_READ: &str = "show";

/// True when a round may run the subcommand with these arguments.
pub fn allowed(sub: Subcommand, args: &[String]) -> bool {
    ROUND.contains(&sub)
        || (sub == Subcommand::Skill && args.first().map(String::as_str) == Some(SKILL_READ))
}

/// Each value of `--home` before a `--` word. A parser keeps the first or
/// the last value, so the guard checks each one.
fn home_flags(args: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word == "--" {
            break;
        }
        if word == "--home" {
            // `--home` with no value: coor refuses the line, and the guard
            // checks the default folder.
            if let Some(value) = words.next() {
                found.push(value.clone());
            }
        } else if let Some(value) = word.strip_prefix("--home=") {
            found.push(value.to_string());
        }
    }
    found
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
/// `coor job run` folder) is not refused, except `coor repo`. When coor cannot find the folder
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
    // #530: `coor repo` deletes branches with the login of the GitHub CLI, so
    // a different settings folder does not make it safe.
    if sub == Subcommand::Repo {
        return Some(
            "a headless session of coor agent run cannot run 'coor repo', with any settings folder: \
             it changes branches with the GitHub login (docs/agent.md, 'coor in a session')"
                .into(),
        );
    }
    let session = Path::new(&session);
    let flags = home_flags(args);
    // No `--home`, or an empty one: the folder is COOR_HOME, then ~/.coor.
    // No folder at all: refuse.
    let default_used = flags.is_empty() || flags.iter().any(String::is_empty);
    let refused = (default_used
        && settings::home_dir(&Overrides::default(), env)
            .map_or(true, |home| same_folder(&home, session)))
        || flags.iter().filter(|flag| !flag.is_empty()).any(|flag| {
            let expanded = settings::expand_home(flag, env).unwrap_or_else(|_| flag.clone());
            same_folder(Path::new(&expanded), session)
        });
    if !refused {
        return None;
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
