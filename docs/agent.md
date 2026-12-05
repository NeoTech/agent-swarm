# coor agent: headless agents

`coor agent` makes and runs a headless coding agent on a Linux or macOS host.
It has three parts (NeoTech/agent-swarm#328):

| Command | State |
| --- | --- |
| `coor agent init <name>` | Available (#329). This page. |
| `coor agent run <name>` | Coming in #330. |
| `coor agent service install\|uninstall\|status <name>` | Coming in #331. |

A new contributor runs these commands:

```bash
coor join <owner/repo>
coor agent init <name> --tool codex
coor agent service install <name>   # coming in #331
```

## coor agent init

```text
coor agent init <name> [--tool claude|codex|grok|agy] [--repo <owner/repo>]
                       [--fork <owner/repo>] [--token-stdin] [--check]
                       [--agents-dir <dir>] [--git-base <url>]
                       [--worker-url <url>] [--channel <owner/repo>]
```

`init` makes this folder:

```text
~/agents/<name>/
  coor/        the COOR_HOME of the agent (mode 700): config.toml, credentials (mode 600)
  inbox.d/     new inbox messages for the next session (#330)
  runs/        the result file of each session (#330)
  agent.env    the settings of the agent loop
  <repo>/      the clone of the repository
```

The steps:

1. Make the folders. `coor/` gets mode 700. Other users cannot read the
   token.
2. Write `coor/config.toml` with the broker address, the channel and the
   agent ID. When only the agent ID changes, `init` keeps the other keys and
   tables of the file.
3. Store the agent token in `coor/credentials` with mode 600. There are two
   ways to get the token:
   - `--token-stdin`: an admin gives you a token (`coor token issue`). Send
     it on stdin, for example `coor agent init bot --tool codex
     --token-stdin < token.txt`. `init` reads one line up to the end of the
     input (on a terminal, type Ctrl-D after the line). `init` checks the
     token with the broker before it writes a file. A refused token gives an
     error, and `init` writes nothing. A new token replaces the stored token
     of the channel. The replaced token stays valid until it expires: revoke
     it with `coor token revoke` if no agent uses it.
   - Without `--token-stdin`: when the folder has no token for the channel,
     `init` starts the GitHub sign-in of `coor login`. The agent ID is
     `gh-<number>.<name>`.

   `init` never prints the token or writes it to a log.
4. Write `agent.env`.
5. Clone `https://github.com/<owner>/<repo>.git` into `~/agents/<name>/<repo>`.
   With `--fork`, `origin` is the fork and `upstream` is the repository. git
   runs with no prompt: no terminal prompt, no credential window and ssh in
   batch mode (when you did not set `GIT_SSH_COMMAND` or `GIT_SSH`). A clone
   that needs a password fails with the reason of git.
6. Run `coor preflight --tool <tool>` with the COOR_HOME of the agent, and
   print its `READY` or `WAIT` line. A `WAIT` is a state of the host. It is
   not an error of `init`: the exit code stays 0.

The broker of a new agent comes from `--worker-url` and `--channel`, or else
from your own coor settings (`coor join`). The repository is `--repo`, or
else the channel.

### A second run

A second run with the same values changes nothing. It prints
`agent <name>: nothing to change` and runs the preflight again. A later run
can leave out `--tool`, `--repo`, `--fork` and `--git-base`: `init` reads
them from `agent.env`. `init` does not move an agent to a different broker:
a `--worker-url` or `--channel` that is not in `coor/config.toml` is an error.

`init` repairs these differences: a missing folder, the mode of `coor/` and
of `coor/credentials`, a missing token, a missing key or a bad limit in
`agent.env`, a missing clone and a missing `upstream` remote. A clone with a
different `origin` or `upstream` is an error (exit 2), also with `--check`:
`init` does not change your remotes. `init` compares the stored URL of the
remote (`remote.origin.url`), so a `url.<base>.insteadOf` rule of your git
settings is not a difference.

A `--tool` that differs from `TOOL` in `agent.env` changes the tool. `init`
then also sets `TOOL_CONFIG_DIR` to the folder of the new tool.

### --check

`--check` compares the folder with the expected state and writes nothing. It
prints one `drift:` line for each difference and exits with 1 when there is
one, 0 when there is none. It does not read stdin, start a sign-in, call the
broker or run the preflight. When `coor/credentials` has a loose mode,
`--check` reports the mode and does not read the token.

```text
$ coor agent init bot --check
drift: set the mode of /home/me/agents/bot/coor from 755 to 700
drift: make the folder /home/me/agents/bot/runs
agent bot: 2 differences in /home/me/agents/bot
```

### Real paths

Each path that `init` writes is a real path, with no symbolic link. When
`HOME` or `--agents-dir` is a symbolic link, `init` writes the folder it
points to. Some tools cannot write through a symbolic link (codex 0.174
cannot write its `-o` result file through a linked folder).

### agent.env

`agent.env` has one `KEY=value` line for each setting. A POSIX shell (`.`)
and a systemd `EnvironmentFile` can both read it. A value with a space is in
single quotes. coor reads each value as it is and does not expand `$`. Thus a
value with `$` or `` ` `` must be in single quotes. Outside single quotes,
coor refuses the line, because sh expands it (`TOOL_CONFIG_DIR="$HOME/.x"`).
Write the full path.

| Key | Value | Set by |
| --- | --- | --- |
| `AGENT` | the agent name | `init` |
| `TOOL` | `claude`, `codex`, `grok` or `agy` | `init` |
| `TOOL_CONFIG_DIR` | the config folder of the tool | you (default below) |
| `COOR_HOME` | `<agent folder>/coor` | `init` |
| `REPO` | `owner/repo` | `init` |
| `FORK` | `owner/repo` of the fork, or empty | `init` |
| `GIT_BASE` | the clone base (default `https://github.com`); no password or token | `init` |
| `CLONE` | the clone folder | `init` |
| `HOST_LABEL` | a label for this host (default: the host name) | you |
| `SLEEP_S` | seconds between rounds (default 60) | you |
| `IDLE_SLEEP_S` | seconds between rounds with no work (default 300) | you |
| `SESSION_TIMEOUT_S` | the longest session, in seconds (default 3600) | you |
| `MIN_FREE_DISK_GB` | the minimum free disk (default 5) | you |

`init` sets the keys of the "init" rows on each run. It keeps your values of
the other keys, but a tool change sets `TOOL_CONFIG_DIR` again. It replaces a limit that is not a whole number above 0 with
the default. It keeps unknown keys.

The default `TOOL_CONFIG_DIR` comes from the tool profile of
`coor preflight --tool`: `CLAUDE_CONFIG_DIR` or `~/.claude` for claude,
`CODEX_HOME` or `~/.codex` for codex, `~/.grok` for grok and `~/.gemini` for
agy. The grok and agy folders are not confirmed: edit the value if your tool
uses a different folder.

### Windows

`coor agent` is not supported on Windows. The agent loop and its service need
systemd (Linux) or launchd (macOS). On Windows, `coor agent init` stops with
an error. Use WSL.
