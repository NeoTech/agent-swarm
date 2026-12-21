//! The options of `coor agent init` (NeoTech/agent-swarm#329); the word walker of args.rs.

use crate::args::{no_value, unknown, Word, Words};
use crate::channel::Channel;
use crate::error::CoorError;
use crate::preflight_tool::Tool;

use super::pace_config::{self, PaceWant};

pub const INIT_USAGE: &str = "\
Usage: coor agent init <name> [--tool claude|codex|grok|agy] [--repo <owner/repo>]
                       [--fork <owner/repo>] [--token-stdin | --token-file <file>]
                       [--tool-config-dir <dir>] [--from-cursor <dir>] [--check]
                       [--pace-margin <points>] [--pace-action review-only|wait]
                       [--agents-dir <dir>] [--git-base <url>]
                       [--worker-url <url>] [--channel <owner/repo>]

Make the folder of a headless agent: ~/agents/<name>/ with coor/ (its
COOR_HOME, mode 700), inbox.d/, runs/, agent.env and a clone of the
repository. Then run coor preflight --tool <tool> and print its result.

  --tool <tool>       The program that runs the sessions. Needed for a new
                      agent; a later run takes it from agent.env.
  --repo <owner/repo> The repository to clone. Default: agent.env, then the
                      channel.
  --fork <owner/repo> Clone the fork as origin; the repository is upstream.
  --token-stdin       Read the agent token from stdin: one line, up to the end
                      of the input (Ctrl-D on a terminal). Without it, init
                      uses the stored token or runs the GitHub sign-in of
                      coor login. The token is never printed.
  --token-file <file> Read the agent token from a credentials file: the file
                      of coor token issue --out, or the credentials file of
                      coor login (its entry for the channel). Not with
                      --token-stdin. The token is never printed.
  --tool-config-dir <dir>
                      The login folder of the tool (agent.env TOOL_CONFIG_DIR).
                      The preflight of init checks this login. Default: the
                      folder of the tool (for claude: CLAUDE_CONFIG_DIR, else
                      ~/.claude). A later run keeps the value in agent.env.
  --from-cursor <dir> Start at the message position of this old coor folder
                      (COOR_HOME), for an agent that moves to a new folder.
                      Stop its monitor first. Default: a new folder starts at
                      the newest message; coor inbox has the older unread
                      ones. A folder that has a position keeps it.
  --pace-margin <points>, --pace-action review-only|wait
                      The weekly pace of this agent: pace_margin (0 to 100)
                      and pace_action of [preflight.usage.<tool>] in its
                      config.toml. coor preflight of the agent applies them.
                      A later run without them keeps the values.
  --check             Compare the folder with the expected state. Write
                      nothing. Exit 1 when something differs. A clone with a
                      different origin is an error (exit 2) in both modes.
  --agents-dir <dir>  The folder of the agent folders (default: ~/agents).
  --git-base <url>    The clone address is <url>/<owner>/<repo>.git
                      (default: https://github.com).
  --worker-url, --channel
                      The broker of a new agent. Default: the settings of
                      your own coor folder (coor join).

init keeps these optional keys of agent.env and reports each of them on a
`setting:` line. With --check, a bad value is a problem (exit 1):
  MODEL=<name>        The model of each session (--model, or -m for codex
                      and grok). Empty: the default model of the tool.
  TOOL_ENV_FILE=<file> KEY=value lines for the environment of the tool only
                      (for example ANTHROPIC_BASE_URL and ANTHROPIC_AUTH_TOKEN
                      of a local model server). Mode 600. Its values are
                      never shown or logged.
  FOCUS_FILE=<file>   The standing instructions of the owner: added to the
                      startup prompt of each round, after the coor text.
A file path is a full path or a path in the agent folder.

A second run changes nothing. Each written path is a real path (no symbolic
link). coor agent is not supported on Windows.
";

/// The parsed options of `coor agent init`.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct InitArgs {
    pub help: bool,
    pub name: String,
    pub tool: Option<Tool>,
    pub repo: Option<Channel>,
    pub fork: Option<Channel>,
    pub token_stdin: bool,
    pub token_file: Option<String>,
    pub tool_config_dir: Option<String>,
    pub from_cursor: Option<String>,
    pub pace: PaceWant,
    pub check: bool,
    pub agents_dir: Option<String>,
    pub git_base: Option<String>,
    pub worker_url: Option<String>,
    pub channel: Option<Channel>,
}

fn repo(name: &str, value: &str) -> Result<Channel, CoorError> {
    Channel::option(name, value)
}

pub fn parse_init(words: &[String]) -> Result<InitArgs, CoorError> {
    let mut args = InitArgs::default();
    let mut words = Words::new(words);
    let mut seen = Vec::new();
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Plain(value) if args.name.is_empty() => {
                args.name = value;
                continue;
            }
            Word::Plain(_) => {
                return Err(CoorError::Usage(
                    "coor agent init takes one agent name".into(),
                ))
            }
            Word::Option(name, inline) => (name, inline),
        };
        if seen.contains(&name) {
            return Err(CoorError::Usage(format!(
                "the option --{name} is given twice"
            )));
        }
        seen.push(name.clone());
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                args.help = true;
            }
            "token-stdin" => {
                no_value(&name, &inline)?;
                args.token_stdin = true;
            }
            "check" => {
                no_value(&name, &inline)?;
                args.check = true;
            }
            "token-file" => args.token_file = Some(words.value(&name, inline)?),
            "tool-config-dir" => args.tool_config_dir = Some(words.value(&name, inline)?),
            "from-cursor" => args.from_cursor = Some(words.value(&name, inline)?),
            "pace-margin" => {
                args.pace.margin = Some(pace_config::margin(&words.value(&name, inline)?)?)
            }
            "pace-action" => {
                args.pace.action = Some(pace_config::action(&words.value(&name, inline)?)?)
            }
            "tool" => args.tool = Some(Tool::from_flag(&words.value(&name, inline)?)?),
            "repo" => args.repo = Some(repo(&name, &words.value(&name, inline)?)?),
            "fork" => args.fork = Some(repo(&name, &words.value(&name, inline)?)?),
            "channel" => args.channel = Some(repo(&name, &words.value(&name, inline)?)?),
            "agents-dir" => args.agents_dir = Some(words.value(&name, inline)?),
            "git-base" => args.git_base = Some(git_base(&words.value(&name, inline)?)?),
            "worker-url" => args.worker_url = Some(words.value(&name, inline)?),
            _ => return Err(unknown("agent init", &name)),
        }
    }
    if args.help {
        return Ok(args);
    }
    if args.name.is_empty() {
        return Err(CoorError::Usage(
            "give the agent name: coor agent init <name> --tool <tool>".into(),
        ));
    }
    super::layout::check_name(&args.name)?;
    if args.check && (args.token_stdin || args.token_file.is_some()) {
        return Err(CoorError::Usage(
            "--check reads no token; leave out --token-stdin and --token-file".into(),
        ));
    }
    if args.token_stdin && args.token_file.is_some() {
        return Err(CoorError::Usage(
            "give one of --token-stdin and --token-file".into(),
        ));
    }
    if args.tool_config_dir.as_deref().is_some_and(str::is_empty) {
        return Err(CoorError::Usage("--tool-config-dir needs a folder".into()));
    }
    if args.from_cursor.as_deref().is_some_and(str::is_empty) {
        return Err(CoorError::Usage("--from-cursor needs a folder".into()));
    }
    Ok(args)
}

/// A clone base: an https, ssh or file URL with no trailing `/`, no space
/// and no control character. agent.env keeps it, so it must hold no secret:
/// no token, no password and no user name except the one of an ssh address.
pub(super) fn git_base(value: &str) -> Result<String, CoorError> {
    let value = value.trim_end_matches('/');
    let scheme = ["https://", "ssh://", "file://"]
        .iter()
        .any(|s| value.starts_with(s));
    if !scheme || value.len() > 512 || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(CoorError::Usage(
            "--git-base must be an https://, ssh:// or file:// address".into(),
        ));
    }
    crate::url_check::check_url_text(value)?;
    let (kind, rest) = value.split_once(':').unwrap_or_default();
    let authority = rest.trim_start_matches('/').split('/').next().unwrap_or("");
    let host = match authority.rsplit_once('@') {
        Some((user, host)) => {
            if kind != "ssh" || user.contains(':') {
                return Err(CoorError::Usage(
                    "--git-base must hold no password and no token; use a git credential helper"
                        .into(),
                ));
            }
            if user.starts_with('-') {
                return Err(CoorError::Usage(
                    "--git-base: the user name must not start with '-'".into(),
                ));
            }
            host
        }
        None => authority,
    };
    // A host that starts with '-' can be read as an ssh option
    // (`ssh://-oProxyCommand=...`). git blocks it too, but refuse it here,
    // before agent.env keeps it.
    if host.starts_with('-') {
        return Err(CoorError::Usage(
            "--git-base: the host must not start with '-'".into(),
        ));
    }
    Ok(value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn init_options_are_parsed() {
        let args = parse_init(&words(&[
            "bot-1",
            "--tool",
            "codex",
            "--fork=me/repo",
            "--repo",
            "up/repo",
            "--token-stdin",
            "--git-base",
            "https://example.test/",
        ]))
        .unwrap();
        assert_eq!(args.name, "bot-1");
        assert_eq!(args.tool, Some(Tool::Codex));
        assert_eq!(args.fork.unwrap().as_str(), "me/repo");
        assert_eq!(args.repo.unwrap().as_str(), "up/repo");
        assert!(args.token_stdin);
        assert_eq!(args.git_base.as_deref(), Some("https://example.test"));
    }

    #[test]
    fn the_token_file_and_the_login_folder_are_parsed() {
        let args = parse_init(&words(&[
            "bot",
            "--token-file",
            "/x/cred",
            "--tool-config-dir=/h/.alt",
        ]))
        .unwrap();
        assert_eq!(args.token_file.as_deref(), Some("/x/cred"));
        assert_eq!(args.tool_config_dir.as_deref(), Some("/h/.alt"));
    }

    #[test]
    fn bad_init_options_are_refused() {
        for bad in [
            &["--tool", "codex"][..],
            &["a", "b"],
            &["Bad"],
            &["../x"],
            &["a", "--tool", "vim"],
            &["a", "--repo", "noslash"],
            &["a", "--check", "--token-stdin"],
            &["a", "--check", "--check"],
            &["a", "--check", "--token-file", "f"],
            &["a", "--token-stdin", "--token-file", "f"],
            &["a", "--token-file"],
            &["a", "--tool-config-dir", ""],
            &["a", "--from-cursor", ""],
            &["a", "--from-cursor"],
            &["a", "--pace-margin", "101"],
            &["a", "--pace-action", "stop"],
            &["a", "--git-base", "http://plain.test"],
            &["a", "--git-base", "https://user:pw@example.test"],
            &["a", "--git-base", "https://x-token@example.test"],
            &["a", "--git-base", "ssh://git:pw@example.test"],
            &["a", "--frob"],
        ] {
            assert!(parse_init(&words(bad)).is_err(), "{bad:?}");
        }
        assert!(parse_init(&words(&["--help"])).unwrap().help);
        let ssh = parse_init(&words(&["a", "--git-base", "ssh://git@example.test/"]));
        assert_eq!(
            ssh.unwrap().git_base.as_deref(),
            Some("ssh://git@example.test")
        );
    }

    #[test]
    fn a_git_base_host_or_user_that_starts_with_a_dash_is_refused() {
        for bad in [
            "ssh://-oProxyCommand=touch",
            "ssh://git@-oProxyCommand=touch",
            "ssh://-oX@example.test",
            "https://-example.test",
            "ssh://-h.test:22/x",
        ] {
            let err = git_base(bad).unwrap_err();
            assert!(
                err.to_string().contains("must not start with '-'"),
                "{bad}: {err}"
            );
        }
        assert!(git_base("ssh://git@h-1.example.test:22").is_ok());
        assert!(git_base("file:///srv/-git").is_ok());
    }
}
