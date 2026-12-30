//! The options of `coor agent run` (NeoTech/agent-swarm#330); the word walker of args.rs.

use crate::args::{no_value, unknown, Word, Words};
use crate::error::CoorError;

pub const RUN_USAGE: &str = "\
Usage: coor agent run <name> [--rounds <n>] [--agents-dir <dir>]

Run the loop of a headless agent that `coor agent init` made. The loop holds
the one monitor of the agent in this process. For each round it reads
agent.env again, runs coor preflight, and starts ONE headless session of the
tool (claude -p, codex exec, grok -p or agy -p) with the startup prompt of
the coor skill and the new inbox messages. The answer of each session goes
to runs/; the loop releases the leases that the session left, then sleeps
SLEEP_S (IDLE_SLEEP_S after an idle answer).

Optional keys of agent.env for each session (see coor agent init --help):
  MODEL          the model of the session; the session start line of
                 loop.log and runs/sessions.tsv show it.
  TOOL_ENV_FILE  KEY=value lines (mode 600) for the environment of the tool
                 only; the log shows the keys, never the values.
  FOCUS_FILE     the standing instructions of the owner, added after the
                 startup prompt under their own heading.
A missing or bad TOOL_ENV_FILE or FOCUS_FILE refuses the start (exit 2) and
is a preflight WAIT before each later round. It is never skipped.

These pause the loop (a running session ends normally):
  the STOP file of the agent folder; the PAUSE file (the same effect, for a
  tool such as a budget pacer: its first line goes to the status); HOLD all,
  HOLD #N of its own work, HOLD <agent id> (GO of the same sender ends it;
  a HOLD ends after 4 h); a FREEZE of a coordinator or an admin (UNFREEZE
  of each of them ends it); DAILY_MAX
  sessions in this UTC day.
A HOLD without a scope and HOLD merges go to the next session (no merge).
After 5 fast failures in a row the loop writes the reason to STOP.

  --rounds <n>        Stop after n sessions (default: run until SIGTERM).
  --agents-dir <dir>  The folder of the agent folders (default: ~/agents).

SIGTERM or Ctrl-C ends the running session and its processes, then the loop.
The log is <agent folder>/loop.log and stderr. On Windows, Ctrl-C ends the
session at once, with no time to finish.
";

/// The parsed options of `coor agent run`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RunArgs {
    pub help: bool,
    pub name: String,
    pub rounds: Option<u64>,
    pub agents_dir: Option<String>,
    /// Windows: this process is the loop itself, not its parent.
    pub inner: bool,
    /// Windows: the file for stdout and stderr of a service loop.
    pub service_log: Option<String>,
    /// Windows: the folders that come first on the PATH of a service loop.
    pub service_path: Option<String>,
}

/// The option of the loop process that `parent_windows.rs` starts. A parent of
/// an older version gives it to a newer loop, so it must not change.
pub const INNER: &str = "inner";
pub const SERVICE_LOG: &str = "service-log";
pub const SERVICE_PATH: &str = "service-path";

pub fn parse_run(words: &[String]) -> Result<RunArgs, CoorError> {
    let mut args = RunArgs::default();
    let mut words = Words::new(words);
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Plain(value) if args.name.is_empty() => {
                args.name = value;
                continue;
            }
            Word::Plain(_) => {
                return Err(CoorError::Usage(
                    "coor agent run takes one agent name".into(),
                ))
            }
            Word::Option(name, inline) => (name, inline),
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                args.help = true;
            }
            "rounds" => {
                let value = words.value(&name, inline)?;
                let rounds = value
                    .parse::<u64>()
                    .ok()
                    .filter(|n| (1..=1_000_000).contains(n))
                    .ok_or_else(|| {
                        CoorError::Usage("--rounds needs a whole number from 1 to 1000000".into())
                    })?;
                args.rounds = Some(rounds);
            }
            "agents-dir" => args.agents_dir = Some(words.value(&name, inline)?),
            // Windows only (#676): the words that the parent process and the
            // Task Scheduler entry give. The help does not name them.
            INNER if cfg!(windows) => {
                no_value(&name, &inline)?;
                args.inner = true;
            }
            SERVICE_LOG if cfg!(windows) => {
                args.service_log = Some(words.value(&name, inline)?);
            }
            SERVICE_PATH if cfg!(windows) => {
                args.service_path = Some(words.value(&name, inline)?);
            }
            _ => return Err(unknown("agent run", &name)),
        }
    }
    if !args.help {
        super::layout::check_name(&args.name)?;
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    /// #468: the help of run and init names the session settings.
    #[test]
    fn the_help_of_run_and_init_names_the_session_settings() {
        for key in ["MODEL", "TOOL_ENV_FILE", "FOCUS_FILE"] {
            assert!(RUN_USAGE.contains(key), "run --help: {key}");
            assert!(
                super::super::init_args::INIT_USAGE.contains(key),
                "init --help: {key}"
            );
        }
        assert!(RUN_USAGE.contains("never the values"));
    }

    #[test]
    fn the_options_are_parsed_and_bad_ones_refused() {
        let args = parse_run(&words(&["bot", "--rounds", "10", "--agents-dir=/a"])).unwrap();
        assert_eq!(args.name, "bot");
        assert_eq!(args.rounds, Some(10));
        assert_eq!(args.agents_dir.as_deref(), Some("/a"));
        assert!(parse_run(&words(&["--help"])).unwrap().help);
        for bad in [
            &["bot", "--rounds", "0"][..],
            &["bot", "--rounds", "x"],
            &["bot", "two"],
            &["Bad/Name"],
            &[],
            &["bot", "--loud"],
        ] {
            assert!(parse_run(&words(bad)).is_err(), "{bad:?}");
        }
    }
}
