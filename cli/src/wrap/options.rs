//! The options of `coor wrap` (NeoTech/agent-swarm#446, #480): the usage text, the words before and after `--`, and the tool name; the command form is in docs/wrap.md.

use std::path::Path;

use crate::args::{no_value, settings_option, unknown, Word, Words};
use crate::error::CoorError;
use crate::settings::Overrides;

use super::config::Deliver;

/// The usage text of `coor wrap`.
pub const USAGE: &str = "\
Usage: coor wrap [--tool <name>] [--deliver <type|channel>] [settings] -- <program> [args...]

Run <program> (for example claude) in a pseudo-terminal of coor. The keys
and the screen of the user pass through. coor runs the one monitor of the
agent and appends each line to <home>/wrap/monitor.log. When a line for the
agent arrives, coor types a fixed nudge line and Enter into the input field
of the tool. A message of 'coor send --direct' from a sender in 'direct_from'
of [wrap] in config.toml is typed as it is (no control characters, at most
2000 characters, at most 15 minutes old). coor types only when the input
field shows and is empty and the user pressed no key. A direct message and
a nudge are typed also while the tool works on a turn, unless
'when_busy = \"hold\"' in [wrap]. 'quiet_limit' of [wrap] makes a nudge wait
for a quiet tool: seconds, or false for no limit (the old rule). The default
is 0: no wait.

  --tool <name>   the profile of the input field (default: the file name of
                  <program>). Built in: claude, codex. Other profiles come from
                  [wrap.tool.<name>]. With no profile, coor types nothing
  --deliver <type|channel>
                  how a line reaches the tool (default: 'deliver' of
                  [wrap], else type). channel: only for the claude profile;
                  coor adds --mcp-config <file> and
                  --dangerously-load-development-channels server:coor to the
                  program, and sends each line as a channel event. Accept
                  the warning dialog of claude at each start

The tool gets the deny policy of [wrap.deny]: a built-in baseline (no force
push, no push to the default branch or to upstream, no gh merge or close, no
git reset --hard, no sudo, no curl, no ssh, rsync or other remote shell
and file transfer) and your commands. claude gets it as
--disallowedTools, codex as a file in $CODEX_HOME/rules. coor does not start
a tool whose rules it cannot apply, unless 'unguarded' names the tool.

The program gets COOR_HOME (the settings folder) and COOR_WRAP_LOG (the log
file). The exit code is the exit code of <program> (1 after a signal). A
headless session of coor agent run cannot run coor wrap.
";

/// The options of `coor wrap`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WrapArgs {
    pub overrides: Overrides,
    pub tool: Option<String>,
    /// `--deliver`: it wins over `deliver` of `[wrap]` (#480).
    pub deliver: Option<Deliver>,
    pub program: Vec<String>,
}

/// Parse the words after `coor wrap`. `Ok(None)` asks for the help text.
pub fn parse(words: &[String]) -> Result<Option<WrapArgs>, CoorError> {
    let usage = || CoorError::Usage(USAGE.lines().next().unwrap_or_default().into());
    let split = words.iter().position(|w| w == "--");
    let mut parsed = WrapArgs::default();
    let mut options = Words::new(&words[..split.unwrap_or(words.len())]);
    while let Some(word) = options.next() {
        let Word::Option(name, inline) = word else {
            return Err(usage());
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                return Ok(None);
            }
            "tool" => {
                if parsed.tool.is_some() {
                    return Err(CoorError::Usage("--tool was given twice".into()));
                }
                let tool = options.value(&name, inline)?;
                if tool.is_empty() || tool.chars().any(char::is_control) {
                    return Err(CoorError::Usage("--tool needs a name".into()));
                }
                parsed.tool = Some(tool);
            }
            "deliver" => {
                let value = options.value(&name, inline)?;
                if parsed.deliver.is_some() {
                    return Err(CoorError::Usage("--deliver was given twice".into()));
                }
                parsed.deliver =
                    Some(Deliver::from_word(&value).ok_or_else(|| {
                        CoorError::Usage("--deliver must be type or channel".into())
                    })?);
            }
            _ if settings_option(&mut parsed.overrides, &mut options, &name, inline.clone())? => {}
            _ => return Err(unknown("wrap", &name)),
        }
    }
    parsed.program = split.map(|at| words[at + 1..].to_vec()).unwrap_or_default();
    if parsed.program.is_empty() {
        return Err(usage());
    }
    Ok(Some(parsed))
}

/// The tool name: `--tool`, else the file name of the program.
pub fn tool_name(args: &WrapArgs) -> String {
    args.tool.clone().unwrap_or_else(|| {
        args.program
            .first()
            .and_then(|program| Path::new(program).file_stem())
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default()
    })
}
