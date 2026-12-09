//! The options of `coor agent soak` (NeoTech/agent-swarm#328, "Done means"); the word walker of args.rs.

use crate::args::{no_value, unknown, Word, Words};
use crate::error::CoorError;

/// The window of the check without `--hours`: the 24 hours of #328.
pub const DEFAULT_HOURS: u64 = 24;
/// The longest window: 30 days.
const MAX_HOURS: u64 = 720;

pub const SOAK_USAGE: &str = "\
Usage: coor agent soak <name>... [--need-tool <tool>]... [--hours <n>]
                       [--agents-dir <dir>]

Check that each named headless agent ran the last n hours (default 24) with no
manual step. The check reads loop.log (and loop.log.1) and runs/sessions.tsv of the
agent folder. It changes nothing and needs no network.

PASS needs all of these:
  - loop.log has a record from before the window, and the loop was running
    and not paused when the window started;
  - no loop end by a signal (a person, a reboot or a new service install)
    and no plain end (--rounds) in the window;
  - an error end is followed by a new start (the service restarted it);
  - no self-stop, no pause (STOP file, HOLD, FREEZE) in the window, and no
    STOP file now;
  - at least one session started in the window;
  - no time longer than 30 min with no loop.log record (a running loop
    writes an alive line each 10 min when it has nothing else to write).

With more than one name or with --need-tool, a summary line comes last. It
is PASS only when each agent passes and, for each --need-tool, at least one
agent that passed used only that tool in the window.

The done-means of NeoTech/agent-swarm#328 is one check:
  coor agent soak <codex agent> <claude agent> --need-tool codex --need-tool claude

  --need-tool <tool>  A tool that one passing agent must use (repeatable).
  --hours <n>         The length of the window, 1 to 720 (default 24).
  --agents-dir <dir>  The folder of the agent folders (default: ~/agents).

Exit status: 0 PASS, 1 FAIL (each problem has a line), 2 a usage or folder
error.
";

/// The parsed options of `coor agent soak`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoakArgs {
    pub help: bool,
    /// The agent names, in the order given, each once.
    pub names: Vec<String>,
    /// The tools of `--need-tool`, in the order given, each once.
    pub need_tools: Vec<String>,
    pub hours: u64,
    pub agents_dir: Option<String>,
}

impl Default for SoakArgs {
    fn default() -> Self {
        SoakArgs {
            help: false,
            names: Vec::new(),
            need_tools: Vec::new(),
            hours: DEFAULT_HOURS,
            agents_dir: None,
        }
    }
}

pub fn parse_soak(words: &[String]) -> Result<SoakArgs, CoorError> {
    let mut args = SoakArgs::default();
    let mut words = Words::new(words);
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Plain(value) => {
                super::layout::check_name(&value)?;
                if args.names.contains(&value) {
                    return Err(CoorError::Usage(format!(
                        "coor agent soak: the agent {value} is named twice"
                    )));
                }
                args.names.push(value);
                continue;
            }
            Word::Option(name, inline) => (name, inline),
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                args.help = true;
            }
            "hours" => {
                let value = words.value(&name, inline)?;
                args.hours = value
                    .parse::<u64>()
                    .ok()
                    .filter(|n| (1..=MAX_HOURS).contains(n))
                    .ok_or_else(|| {
                        CoorError::Usage(format!(
                            "--hours needs a whole number from 1 to {MAX_HOURS}"
                        ))
                    })?;
            }
            "need-tool" => {
                let tool = words.value(&name, inline)?;
                if tool.is_empty() || tool.contains(char::is_whitespace) {
                    return Err(CoorError::Usage(
                        "--need-tool needs a tool name with no space".into(),
                    ));
                }
                if !args.need_tools.contains(&tool) {
                    args.need_tools.push(tool);
                }
            }
            "agents-dir" => args.agents_dir = Some(words.value(&name, inline)?),
            _ => return Err(unknown("agent soak", &name)),
        }
    }
    if !args.help && args.names.is_empty() {
        return Err(CoorError::Usage(
            "coor agent soak needs at least one agent name".into(),
        ));
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_options_are_parsed_and_bad_ones_refused() {
        let args = parse_soak(&words(&["bot"])).unwrap();
        assert_eq!(args.hours, 24);
        assert_eq!(args.agents_dir, None);
        let args = parse_soak(&words(&["bot", "--hours", "48", "--agents-dir=/a"])).unwrap();
        assert_eq!(args.names, vec!["bot"]);
        assert_eq!(args.hours, 48);
        assert_eq!(args.agents_dir.as_deref(), Some("/a"));
        assert!(parse_soak(&words(&["--help"])).unwrap().help);
        for bad in [
            &["bot", "--hours", "0"][..],
            &["bot", "--hours", "721"],
            &["bot", "--hours", "x"],
            &["bot", "bot"],
            &["bot", "--need-tool"],
            &["bot", "--need-tool", ""],
            &["bot", "--need-tool", "a b"],
            &["--need-tool", "codex"],
            &["Bad/Name"],
            &[],
            &["bot", "--loud"],
        ] {
            assert!(parse_soak(&words(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn several_names_and_needed_tools_are_kept_in_order() {
        let args = parse_soak(&words(&[
            "cx",
            "--need-tool",
            "codex",
            "cl",
            "--need-tool=claude",
            "--need-tool",
            "codex",
        ]))
        .unwrap();
        assert_eq!(args.names, vec!["cx", "cl"]);
        assert_eq!(args.need_tools, vec!["codex", "claude"]);
    }
}
