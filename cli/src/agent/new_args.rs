//! The options of `coor agent new` (NeoTech/agent-swarm#497): the word walker of args.rs; the tool words after `--` as `coor wrap` takes them.

use crate::args::{no_value, unknown, Word, Words};
use crate::channel::Channel;
use crate::error::CoorError;
use crate::preflight_tool::Tool;

use super::pace_config::{self, PaceWant};

pub const NEW_USAGE: &str = "\
Usage: coor agent new <name> [--mode wrap|headless] [--tool claude|codex|grok|agy]
                      [--role reader|sender|worker] [--token-file <file> | --token-stdin]
                      [--repo <owner/repo>] [--fork <owner/repo>] [--git-base <url>]
                      [--workdir <dir>] [--home <dir>] [--direct-from <agent id>]...
                      [--quiet-limit <seconds>] [--skip-permissions]
                      [--tool-config-dir <dir>] [--from-cursor <dir>]
                      [--pace-margin <points>] [--pace-action review-only|wait]
                      [--worker-url <url>] [--channel <owner/repo>] [--agents-dir <dir>]
                      [--force] [--check] [--interactive] [-- <tool args>...]

Make a new agent, or check and repair one: its folder ~/agents/<name>/ with
coor/ (its COOR_HOME, mode 700; credentials mode 600) and the work folder.
Then run coor doctor and coor preflight --tool <tool> and print the results.
A second run changes nothing that is correct and repairs the file modes.

  --mode <mode>       wrap: a session that you start, in coor wrap (start.sh).
                      headless: the steps of coor agent init; then run
                      coor agent service install <name>. A later run takes
                      the mode from the folder.
  --tool <tool>       The program of the agent. A later run takes it from
                      the folder.
  --role <role>       The role of the GitHub sign-in, as coor join --role
                      (default: worker). An access request that waits for an
                      admin is a state: run the same command again after the
                      approval.
  --token-file <file> A token that an admin issued (coor token issue --out),
  --token-stdin       or one line on stdin. Default: the stored token, else
                      the GitHub sign-in of coor login. No token is printed.
  --repo, --fork, --git-base
                      The clone of the work folder, as coor agent init.
  --workdir <dir>     wrap: use this existing folder as the work folder; no
                      clone.
  --home <dir>        wrap: the COOR_HOME of the agent (default:
                      ~/agents/<name>/coor).
  --direct-from <id>  wrap: a sender whose direct messages coor wrap types
                      (repeat it). --direct-from '' or no flag: none, nudges
                      only. A later run keeps the list of config.toml.
  --quiet-limit <s>   wrap: quiet_limit of [wrap] (seconds, 0 to 86400).
  --skip-permissions  wrap, claude only: add --dangerously-skip-permissions
                      to the start line. Claude Code then runs each tool
                      call with no question. Use it only in a sandbox.
  -- <tool args>      wrap: more words for the tool in the start line.
  --tool-config-dir, --from-cursor
                      As coor agent init (--from-cursor also for wrap).
  --pace-margin, --pace-action
                      The weekly pace of this agent, as coor agent init.
  --worker-url, --channel
                      The broker. Default: the settings of your own coor
                      folder, else the .coor.toml of --channel (coor join).
  --agents-dir <dir>  The folder of the agent folders (default: ~/agents).
  --force             Accept an agent id that has a live stream (coor who)
                      or that does not match the pattern of coor notes, and
                      replace a skill file that differs.
  --check             Report the differences. Write nothing. Exit 1 when
                      something differs.

On Windows, only --mode headless is supported (coor wrap needs Linux or macOS).
";

/// The kind of agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Wrap,
    Headless,
}

impl Mode {
    pub const NAMES: [&'static str; 2] = ["wrap", "headless"];

    pub fn from_flag(value: &str) -> Result<Mode, CoorError> {
        match value {
            "wrap" => Ok(Mode::Wrap),
            "headless" => Ok(Mode::Headless),
            _ => Err(CoorError::Usage("--mode must be wrap or headless".into())),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Wrap => "wrap",
            Mode::Headless => "headless",
        }
    }
}

/// The parsed options of `coor agent new`.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct NewArgs {
    pub help: bool,
    pub name: String,
    pub mode: Option<Mode>,
    pub tool: Option<Tool>,
    pub role: Option<String>,
    pub token_stdin: bool,
    pub token_file: Option<String>,
    pub repo: Option<Channel>,
    pub fork: Option<Channel>,
    pub git_base: Option<String>,
    pub workdir: Option<String>,
    pub home: Option<String>,
    /// `Some` when `--direct-from` is given; an empty value gives no sender.
    pub direct_from: Option<Vec<String>>,
    pub quiet_limit: Option<u64>,
    pub skip_permissions: bool,
    pub tool_config_dir: Option<String>,
    pub from_cursor: Option<String>,
    pub pace: PaceWant,
    pub worker_url: Option<String>,
    pub channel: Option<Channel>,
    pub agents_dir: Option<String>,
    pub force: bool,
    pub check: bool,
    pub interactive: bool,
    /// The words after `--`. `None`: no `--`.
    pub tool_args: Option<Vec<String>>,
}

/// A sender of `direct_from`: an agent id or a console sender (docs/wrap.md).
pub fn sender(id: &str) -> bool {
    let id = id
        .strip_prefix("web-console:")
        .map_or_else(|| id.to_string(), |user| format!("web-console-{user}"));
    crate::message::is_agent_id(&id)
}

fn flag(
    args: &mut NewArgs,
    name: &str,
    inline: Option<String>,
    words: &mut Words,
) -> Result<(), CoorError> {
    let value = |words: &mut Words| words.value(name, inline.clone());
    let repo = |text: String| Channel::option(name, &text);
    match name {
        "help" | "token-stdin" | "skip-permissions" | "force" | "check" | "interactive" => {
            no_value(name, &inline)?;
            match name {
                "help" => args.help = true,
                "token-stdin" => args.token_stdin = true,
                "skip-permissions" => args.skip_permissions = true,
                "force" => args.force = true,
                "check" => args.check = true,
                _ => args.interactive = true,
            }
        }
        "mode" => args.mode = Some(Mode::from_flag(&value(words)?)?),
        "tool" => args.tool = Some(Tool::from_flag(&value(words)?)?),
        "role" => {
            let role = value(words)?;
            if !matches!(role.as_str(), "reader" | "sender" | "worker") {
                return Err(CoorError::Usage(
                    "--role must be reader, sender or worker".into(),
                ));
            }
            args.role = Some(role);
        }
        "token-file" => args.token_file = Some(value(words)?),
        "repo" => args.repo = Some(repo(value(words)?)?),
        "fork" => args.fork = Some(repo(value(words)?)?),
        "channel" => args.channel = Some(repo(value(words)?)?),
        "git-base" => args.git_base = Some(super::init_args::git_base(&value(words)?)?),
        "workdir" => args.workdir = Some(value(words)?),
        "home" => args.home = Some(value(words)?),
        "tool-config-dir" => args.tool_config_dir = Some(value(words)?),
        "from-cursor" => args.from_cursor = Some(value(words)?),
        "pace-margin" => args.pace.margin = Some(pace_config::margin(&value(words)?)?),
        "pace-action" => args.pace.action = Some(pace_config::action(&value(words)?)?),
        "worker-url" => args.worker_url = Some(value(words)?),
        "agents-dir" => args.agents_dir = Some(value(words)?),
        "quiet-limit" => {
            let text = value(words)?;
            let seconds = text.parse::<u64>().ok().filter(|s| *s <= 86_400);
            args.quiet_limit = Some(seconds.ok_or_else(|| {
                CoorError::Usage("--quiet-limit must be seconds from 0 to 86400".into())
            })?);
        }
        _ => return Err(unknown("agent new", name)),
    }
    Ok(())
}

pub fn parse_new(words: &[String]) -> Result<NewArgs, CoorError> {
    let mut args = NewArgs::default();
    let split = words.iter().position(|w| w == "--");
    if let Some(at) = split {
        args.tool_args = Some(words[at + 1..].to_vec());
    }
    let mut words = Words::new(&words[..split.unwrap_or(words.len())]);
    let mut seen: Vec<String> = Vec::new();
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Plain(value) if args.name.is_empty() => {
                args.name = value;
                continue;
            }
            Word::Plain(_) => {
                return Err(CoorError::Usage(
                    "coor agent new takes one agent name".into(),
                ))
            }
            Word::Option(name, inline) => (name, inline),
        };
        if name == "direct-from" {
            let id = words.value(&name, inline)?;
            let list = args.direct_from.get_or_insert_with(Vec::new);
            if id.is_empty() {
                continue;
            }
            if !sender(&id) {
                return Err(CoorError::Usage(format!(
                    "--direct-from {id}: not an agent id"
                )));
            }
            list.push(id);
            continue;
        }
        if seen.contains(&name) {
            return Err(CoorError::Usage(format!(
                "the option --{name} is given twice"
            )));
        }
        seen.push(name.clone());
        flag(&mut args, &name, inline, &mut words)?;
    }
    if args.help {
        return Ok(args);
    }
    check(&args)?;
    Ok(args)
}

/// The rules between options. `--mode` can still be missing here: the
/// folder or the question gives it.
fn check(args: &NewArgs) -> Result<(), CoorError> {
    let usage = |text: &str| Err(CoorError::Usage(text.into()));
    if args.name.is_empty() {
        return usage("give the agent name: coor agent new <name> --mode wrap|headless");
    }
    super::layout::check_name(&args.name)?;
    if args.token_stdin && args.token_file.is_some() {
        return usage("give one of --token-stdin and --token-file");
    }
    if args.check && (args.token_stdin || args.token_file.is_some()) {
        return usage("--check reads no token; leave out --token-stdin and --token-file");
    }
    if args.check && args.interactive {
        return usage("--check asks nothing; leave out --interactive");
    }
    if args.interactive && args.token_stdin {
        return usage("--interactive reads the answers on stdin; give the token with --token-file");
    }
    for (name, value) in [
        ("--workdir", &args.workdir),
        ("--home", &args.home),
        ("--tool-config-dir", &args.tool_config_dir),
        ("--from-cursor", &args.from_cursor),
        ("--token-file", &args.token_file),
    ] {
        if value.as_deref().is_some_and(str::is_empty) {
            return usage(&format!("{name} needs a value"));
        }
    }
    if args.workdir.is_some()
        && (args.repo.is_some() || args.fork.is_some() || args.git_base.is_some())
    {
        return usage("--workdir uses an existing folder; leave out --repo, --fork and --git-base");
    }
    if args.skip_permissions && args.tool.is_some_and(|t| t != Tool::Claude) {
        return usage("--skip-permissions is for claude only; give the flag of the tool after --");
    }
    check_mode(args)
}

/// The rules of the mode. `coor agent new` runs them again when the folder
/// or the question gives the mode.
pub fn check_mode(args: &NewArgs) -> Result<(), CoorError> {
    let usage = |text: &str| Err(CoorError::Usage(text.into()));
    if args.mode == Some(Mode::Headless) {
        let wrap_only = [
            ("--workdir", args.workdir.is_some()),
            ("--home", args.home.is_some()),
            ("--direct-from", args.direct_from.is_some()),
            ("--quiet-limit", args.quiet_limit.is_some()),
            ("--skip-permissions", args.skip_permissions),
            ("-- <tool args>", args.tool_args.is_some()),
        ];
        if let Some((name, _)) = wrap_only.iter().find(|(_, given)| *given) {
            return usage(&format!("{name} is for --mode wrap only"));
        }
    }
    if args.mode == Some(Mode::Wrap) && args.tool_config_dir.is_some() {
        return usage(
            "--tool-config-dir is for --mode headless only; a wrapped tool uses your login",
        );
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_options_and_the_tool_words_are_parsed() {
        let args = parse_new(&words(&[
            "bot",
            "--mode",
            "wrap",
            "--tool=claude",
            "--direct-from",
            "boss",
            "--direct-from",
            "web-console:ann",
            "--quiet-limit",
            "30",
            "--role",
            "sender",
            "--skip-permissions",
            "--",
            "--model",
            "opus",
        ]))
        .unwrap();
        assert_eq!(args.mode, Some(Mode::Wrap));
        assert_eq!(args.tool, Some(Tool::Claude));
        assert_eq!(args.direct_from.unwrap(), ["boss", "web-console:ann"]);
        assert_eq!(args.quiet_limit, Some(30));
        assert_eq!(args.role.as_deref(), Some("sender"));
        assert!(args.skip_permissions);
        assert_eq!(args.tool_args.unwrap(), ["--model", "opus"]);
        // An empty --direct-from: no sender, but the list is given.
        let none = parse_new(&words(&["bot", "--direct-from", ""])).unwrap();
        assert_eq!(none.direct_from, Some(Vec::new()));
        assert_eq!(none.mode, None);
        assert!(parse_new(&words(&["--help"])).unwrap().help);
    }

    #[test]
    fn bad_options_are_refused() {
        for bad in [
            &["--mode", "wrap"][..],
            &["a", "b"],
            &["Bad"],
            &["a", "--mode", "service"],
            &["a", "--role", "admin"],
            &["a", "--tool", "vim"],
            &["a", "--direct-from", "Not An Id"],
            &["a", "--quiet-limit", "86401"],
            &["a", "--quiet-limit", "-1"],
            &["a", "--token-stdin", "--token-file", "f"],
            &["a", "--check", "--token-file", "f"],
            &["a", "--check", "--interactive"],
            &["a", "--interactive", "--token-stdin"],
            &["a", "--workdir", "/w", "--repo", "o/r"],
            &["a", "--tool", "codex", "--skip-permissions"],
            &["a", "--mode", "headless", "--workdir", "/w"],
            &["a", "--mode", "headless", "--direct-from", "boss"],
            &["a", "--mode", "headless", "--", "x"],
            &["a", "--mode", "wrap", "--tool-config-dir", "/c"],
            &["a", "--mode", "wrap", "--mode", "wrap"],
            &["a", "--home", ""],
            &["a", "--pace-margin", "-1"],
            &["a", "--frob"],
        ] {
            assert!(parse_new(&words(bad)).is_err(), "{bad:?}");
        }
    }
}
