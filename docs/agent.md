# coor agent: headless agents

`coor agent` makes and runs a headless coding agent on a Linux, macOS or Windows host.
It has three parts (NeoTech/agent-swarm#328):

| Command | State |
| --- | --- |
| `coor agent new <name>` | Available (#497). See [coor agent new](#coor-agent-new). |
| `coor agent list` | Available (#497). See [coor agent list](#coor-agent-list). |
| `coor agent init <name>` | Available (#329). This page. |
| `coor agent run <name>` | Available (#330). See [coor agent run](#coor-agent-run). |
| `coor agent service install\|check\|remove <name>` | Available (#331). See [coor agent service](#coor-agent-service). |
| `coor agent soak <name>...` | Available (#328). See [coor agent soak](#coor-agent-soak). |

A new contributor runs these commands:

```bash
coor join <owner/repo>
coor agent init <name> --tool codex
coor agent service install <name>
```

For an interactive session in the folder of an agent, use `coor wrap --home
~/agents/<name>/coor -- claude`. coor then types nudges and direct messages
into the session. Stop the loop of the agent first: the two use one
monitor cursor. See [coor wrap](wrap.md).

## Quick start on a host with several logins

Example: one host has two logins of claude. The login of the shell is
`~/.claude`. The agent must use the second login, `~/.claude-agent`.

1. Log in to claude with the folder of the agent, once:
   `CLAUDE_CONFIG_DIR=~/.claude-agent claude`.
2. An admin issues the token to a file. The token does not go to the screen:

   ```bash
   coor token issue bot --role worker --out ~/bot.cred
   ```

3. Make the agent. `--tool-config-dir` is the login folder. `--token-file`
   takes the file of step 2:

   ```bash
   coor agent init bot --tool claude \
     --tool-config-dir ~/.claude-agent --token-file ~/bot.cred
   rm ~/bot.cred
   ```

   Without `--tool-config-dir`, `init` writes `TOOL_CONFIG_DIR=$HOME/.claude`
   (the default of the tool) and the agent runs with the login of that folder.
   The variable `CLAUDE_CONFIG_DIR` of your shell is read only as that
   default. The preflight of `init` uses the login folder that `agent.env`
   holds, not the login of your shell, so its `READY` is about the login of
   the agent. A later run keeps the value. To change the folder later, run
   `init` again with `--tool-config-dir`, or edit `TOOL_CONFIG_DIR` in
   `agent.env`.

4. `coor agent service install bot`.

`--token-file` reads two formats:

- the `token = "..."` line of the file that `coor token issue --out` wrote;
- the `[tokens]` table of the `credentials` file that `coor login` wrote. `init`
  takes the entry of the channel of the agent (`--channel`). If the table has
  no entry for the channel, `init` uses the `token` line. If there is no
  `token` line, it stops with an error.

To move an agent that signed in with `coor login`, stop the old session and
give its file: `--token-file <old settings folder>/credentials`. The new agent
then has the agent ID of the old one. Do not run the two at the same time.

The file must be a regular file with mode 600. `init` checks the token with
the broker before it writes anything. Not with `--token-stdin` (give one of them). If you prefer
stdin, this keeps the token off the screen and the command line:
`sed -n 's/^token = "\(.*\)"$/\1/p' ~/bot.cred | coor agent init bot
--token-stdin`.

## coor agent new

```text
coor agent new <name> [--mode wrap|headless] [--tool claude|codex|grok|agy]
                      [--role reader|sender|worker] [--token-file <file> | --token-stdin]
                      [--repo <owner/repo>] [--fork <owner/repo>] [--git-base <url>]
                      [--workdir <dir>] [--home <dir>] [--direct-from <agent id>]...
                      [--quiet-limit <seconds>] [--skip-permissions]
                      [--tool-config-dir <dir>] [--from-cursor <dir>]
                      [--pace-margin <points>] [--pace-action review-only|wait]
                      [--worker-url <url>] [--channel <owner/repo>] [--agents-dir <dir>]
                      [--force] [--check] [--interactive] [-- <tool args>...]
```

`coor agent new` makes the two kinds of agent with one command
(NeoTech/agent-swarm#497):

- `--mode headless`: a loop of headless sessions. `new` runs the steps of
  [coor agent init](#coor-agent-init) through the same function, then
  `coor doctor`. The last line is the next step:
  `next: coor agent service install <name>`.
- `--mode wrap`: a session that you start yourself in
  [coor wrap](wrap.md). coor types nudges and direct messages into it.

Example of a wrapped agent and of a headless agent:

```bash
coor agent new bot --mode wrap --tool claude --direct-from gh-1.lead
coor agent new night --mode headless --tool codex
```

### The folder of a wrapped agent

One host has one place for agents: `~/agents/<name>/` (`--agents-dir`
changes it), as for a headless agent.

```text
~/agents/<name>/
  coor/        the COOR_HOME of the agent (mode 700): config.toml, credentials (mode 600)
  wrap.env     the settings of the wrapped agent (mode 600); it marks the mode wrap
  start.sh     the start script (mode 700)
  <repo>/      the clone of the repository (not with --workdir)
```

`--home <dir>` puts the COOR_HOME in a different folder, for example the
folder `~/.coor-<name>` of an agent that you made by hand. A later run reads
it from `wrap.env`.

The steps:

1. Make the folders. `coor/` gets mode 700.
2. Get the token, check the agent ID, and write `coor/config.toml` with the
   broker address, the channel and the agent ID. The token comes from the
   stored token, else `--token-file` or `--token-stdin`, else the GitHub
   sign-in of `coor login` with the role of `--role` (default `worker`, as for
   `coor join`). The token goes to `coor/credentials` (mode 600). coor never
   prints it.
3. Write the `[wrap]` table of `config.toml`: `direct_from` from the
   `--direct-from` options (none: nudges only), and `quiet_limit` only when
   `--quiet-limit` is given. coor writes no key that has the default value,
   except `direct_from`. A later run keeps the values of the file, unless a
   flag gives a different value.
4. Set the message position of a new folder. The rule is the same as for
   `init`: see [the message position](#the-message-position).
5. Write `wrap.env`.
6. Clone the repository as `init` does (`--repo`, `--fork`, `--git-base`), or
   use the existing folder of `--workdir` with no clone.
7. Install the coor skill in the work folder as `coor skill install` does:
   `.claude/skills/coor/SKILL.md`. A file that differs stays. The output
   says so. `--force` replaces it.
8. Write `start.sh` and print the start line:

   ```text
   start: cd <work folder> && COOR_HOME=<folder>/coor coor wrap --tool <tool> -- <tool> [<tool args>]
   ```

   The words after `--` of `agent new` go into the start line. A later run
   keeps them. `--skip-permissions` (claude only) adds
   `--dangerously-skip-permissions`: Claude Code then runs each tool call with
   no question. Use it only on a host or in a container that the agent can
   damage with no loss. coor does not add it by default.
9. Run `coor doctor` and `coor preflight --tool <tool>` with the COOR_HOME of
   the agent, and print the results. A `WAIT` of the preflight is a state of
   the host, not an error. A failed doctor gives exit 1.

claude and codex have built-in profiles of `coor wrap` (#521). For grok
and agy the output says that coor types nothing into the session until a
`[wrap.tool.<name>]` profile is in `config.toml`. See
[Tool profiles](wrap.md#tool-profiles).

### Checks of the agent ID

Before coor writes a new token, it checks its agent ID:

- the agent ID must match the agent ID pattern of the channel notes
  (`coor notes`);
- no live stream of `coor who` can have the same agent ID. Two agents with
  one ID share their leases and their direct messages.

- no other agent folder in `~/agents` can have the same agent ID (for
  example a second folder made with the same token).

`--force` accepts the ID. A stored token that does not change is not checked
again, so a second run of a running agent is not refused.

`coor agent new` refuses an agent folder that is a symbolic link: the run
would change the folder that the link points to.

### The access request

An account that can only read the repository gets no token at the GitHub
sign-in. The broker records an access request. `agent new` then keeps the
folders and `config.toml` (with no agent ID), prints the text of the broker
and the next step, and exits with 1. An admin runs
`coor admin access approve <login>`. Then run the same `coor agent new`
command again. It continues from there. A wrapped agent also has its
`wrap.env` then, so `coor agent new <name>` with only the name continues.

### A second run and --check

A second run with only the name changes nothing that is correct. It takes
the mode, the tool, the COOR_HOME, the work folder and the tool words from
the folder. It repairs the modes of `coor/`, `credentials`, `wrap.env` and
`start.sh`. With `--check`, `new` reports each difference and writes
nothing. The exit code is 1 when something differs.

### The --interactive convention

The flags are the interface. Each question has a flag. The rules of all
setup commands are in [the --interactive convention](interactive.md).

- Without `--interactive`, coor asks nothing, also on a terminal. A missing
  value (for example the mode of a new agent) is an error that names the flag
  and says that `--interactive` asks for it.
- `--interactive` asks only for the values that the flags do not give: the
  mode, the tool, the channel (when you have no coor settings) and, for a new
  `[wrap]` table, the senders of `direct_from`.
- Then it shows a summary of the values and asks to confirm. `no`, Ctrl-C or
  the end of the input changes nothing.
- `--interactive` needs a terminal on stdin and stdout. Without one, it is an
  error.
- coor never asks for a token. Give it with `--token-file`, `--token-stdin`
  (not with `--interactive`) or the GitHub sign-in.
- An agent session cannot run `coor agent new`: the deny list of a session
  has `Bash(coor agent:*)`.

### How new, join and init relate

- `coor join` connects your own settings folder (`~/.coor`) to a channel.
- `coor agent init` makes the folder of a headless agent.
- `coor agent new` makes a wrapped or a headless agent. It uses the broker
  discovery of `join`, the sign-in of `coor login` and the steps of `init`.

On Windows, `coor agent new` makes headless agents only. See
[Windows](#windows).

## coor agent list

```text
coor agent list [--json] [--agents-dir <dir>]
```

`list` shows the agents in `~/agents`: the name, the mode (`wrap` or
`headless`), the tool, the agent ID and the folder. It reads only files:

- `SERVICE` is `yes` when the unit file of `coor agent service` is there.
- `RUNNING` is `yes` when a process holds the cursor lock of the COOR_HOME
  (`coor agent run`, `coor wrap` or `coor monitor`).

coor does not read the process list. `list` works on each system.

## coor agent init

```text
coor agent init <name> [--tool claude|codex|grok|agy] [--repo <owner/repo>]
                       [--fork <owner/repo>] [--token-stdin | --token-file <file>]
                       [--tool-config-dir <dir>] [--from-cursor <dir>] [--check]
                       [--pace-margin <points>] [--pace-action review-only|wait]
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
   - `--token-file <file>`: the credentials file that `coor token issue
     --out` or `coor login` wrote. `init` reads the entry of the channel in
     `[tokens]`, else the `token` line, and checks it as for
     `--token-stdin`. The file needs mode 600.
   - Without `--token-stdin` and `--token-file`: when the folder has no token for the channel,
     `init` starts the GitHub sign-in of `coor login`. The agent ID is
     `gh-<number>.<name>`.

   `init` never prints the token or writes it to a log.
4. Set the message position of a new folder. See
   [the message position](#the-message-position).
5. Write `agent.env`.
6. Clone `https://github.com/<owner>/<repo>.git` into `~/agents/<name>/<repo>`.
   With `--fork`, `origin` is the fork and `upstream` is the repository. git
   runs with no prompt: no terminal prompt, no credential window and ssh in
   batch mode (when you did not set `GIT_SSH_COMMAND` or `GIT_SSH`). A clone
   that needs a password fails with the reason of git.
7. Run `coor preflight --tool <tool>` with the COOR_HOME of the agent, and
   print its `READY` or `WAIT` line. A `WAIT` is a state of the host. It is
   not an error of `init`: the exit code stays 0.

The broker of a new agent comes from `--worker-url` and `--channel`, or else
from your own coor settings (`coor join`). The repository is `--repo`, or
else the channel.

### The message position

The agent keeps its position in the channel in the cursor file of `coor/`
(`cursor-<owner>.<repo>`). When the folder has no position, `init` sets it:

- Without `--from-cursor`: the newest message of the channel. The loop gets
  only the messages that come after `init`. Old orders and old `GO` lines do
  not go to the first session, also when the agent ID is not new
  (NeoTech/agent-swarm#436). The direct messages that the agent did not
  acknowledge stay in `coor inbox`. A `HOLD` or a `FREEZE` from before `init`
  does not pause the new loop: its sender must send it again.
- With `--from-cursor <dir>`: the position of the old coor folder `<dir>`
  (the `COOR_HOME` of the kit). The loop then gets each message that the old
  monitor did not read, and no message a second time. Stop the old monitor
  first: `init` refuses a folder whose monitor runs. These are also errors
  (exit 2): a folder with no position for the channel, and a position after
  the newest message (a folder of a different broker).

A folder that has a position keeps it. A later `--from-cursor` with a
different position then only prints a note. To use it, stop the agent, delete
the cursor file and run `init` again.

`coor agent run` uses the same rule: a folder with no position (made by an
older coor) starts at the newest message. `loop.log` names that message and
the first direct message that is unread.

### A second run

A second run with the same values changes nothing. It prints
`agent <name>: nothing to change` and runs the preflight again. A later run
can leave out `--tool`, `--repo`, `--fork` and `--git-base`: `init` reads
them from `agent.env`. `init` does not move an agent to a different broker:
a `--worker-url` or `--channel` that is not in `coor/config.toml` is an error.

`init` repairs these differences: a missing folder, the mode of `coor/` and
of `coor/credentials`, a missing token, a missing message position, a
missing key or a bad limit in `agent.env`, a missing clone and a missing `upstream` remote. A clone with a
different `origin` or `upstream` is an error (exit 2), also with `--check`:
`init` does not change your remotes. `init` compares the stored URL of the
remote (`remote.origin.url`), so a `url.<base>.insteadOf` rule of your git
settings is not a difference.

Each run also prints one `setting:` line for `MODEL`, `TOOL_ENV_FILE` and
`FOCUS_FILE` (see [model, tool environment and
focus](#model-tool-environment-and-focus)). `init` does not change these
keys. With `--check`, a model that the tool does not take or a missing or
bad file is a setting problem, and the exit is 1.

`--tool-config-dir <dir>` sets `TOOL_CONFIG_DIR` to the real path of `<dir>`.
A relative `TOOL_CONFIG_DIR` that you write by hand (for codex, a folder
outside the clone, see [codex](#codex)) starts in the clone, where
the session runs.
It replaces the value in `agent.env`, also for a tool that did not change. The
usage check of the preflight reads that login: `init` gives the folder to the
tool in its own variable (`CLAUDE_CONFIG_DIR` for claude, `CODEX_HOME` for
codex). The tools grok and agy have no known variable: the check runs in the
environment of your shell.

A `--tool` that differs from `TOOL` in `agent.env` changes the tool. `init`
then also sets `TOOL_CONFIG_DIR` to the folder of the new tool.

### The weekly pace of an agent

`--pace-margin <points>` (0 to 100) and `--pace-action review-only|wait` set
the pace check of this agent (#531). `init` and `coor agent new` write
`pace_margin` and `pace_action` into `[preflight.usage.<tool>]` of
`coor/config.toml`. Each agent has its own file, so two agents of one tool on
different logins can have different values:

```bash
coor agent init day --tool claude --tool-config-dir ~/.claude-a --pace-margin 10
coor agent init night --tool claude --tool-config-dir ~/.claude-b \
  --pace-margin 0 --pace-action wait
```

`coor preflight` in the folder of the agent applies them. The rule is in
[the protocol](protocol.md), section 25, "Pace check". A later run with
other values updates the file. A run without the flags keeps the values.
`--pace-action` needs a `pace_margin`: from the flag or from the file. To
turn the check off, delete the two keys.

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
| `SESSION_BEAT_S` | seconds between two sends of the `session` status while a session runs (default 900, at most 3600; optional) | you |
| `MIN_FREE_DISK_GB` | the minimum free disk (default 5) | you |

An example file with a comment for each key is
[`examples/config/headless-agent.env`](../examples/config/headless-agent.env).

`init` sets the keys of the "init" rows on each run. It keeps your values of
the other keys, but a tool change sets `TOOL_CONFIG_DIR` again. It replaces a limit that is not a whole number above 0 with
the default. It keeps unknown keys.

The default `TOOL_CONFIG_DIR` comes from the tool profile of
`coor preflight --tool`: `CLAUDE_CONFIG_DIR` or `~/.claude` for claude,
`CODEX_HOME` or `~/.codex` for codex, `~/.grok` for grok and `~/.gemini` for
agy. The grok and agy folders are not confirmed: edit the value if your tool
uses a different folder.

## coor agent run

```text
coor agent run <name> [--rounds <n>] [--agents-dir <dir>]
```

The loop of one agent. It runs until SIGTERM (or `--rounds` sessions).

- **One monitor, in the same process.** The loop holds the one monitor of the
  agent COOR_HOME: the agent is live in `coor who`, and its leases get the
  heartbeat. A second `coor monitor` or a second loop of the agent is refused.
  A monitor that is more than 1000 messages behind reads only the last 500 and
  logs the skipped range (`monitor: skipped the messages A to B unread`);
  direct messages stay in `coor inbox`.
- **One round.** Read `agent.env` again, run `coor preflight --tool <tool>`
  (exit 0 or 10: go; 20: wait `retry`; a new codex folder with no session file
  does not wait, #579), then start ONE headless session in the
  clone with a closed stdin. The prompt is the marked section of the coor
  skill (`.claude/skills/coor/SKILL.md` of the clone, else the skill built into
  coor). The new direct messages go to the session as
  `inbox.d/<stamp>.jsonl`.
- **The tools.** See [the tool lists of a session](#the-tool-lists-of-a-session)
  for each list and limit. `claude -p` (CLAUDE_CONFIG_DIR, acceptEdits with allow and
  deny lists), `codex exec -C <clone> -s workspace-write` (CODEX_HOME,
  [its writable folders](#codex), `-o` result file),
  `grok -p` (no API key, `--always-approve` with the deny list, web off) and
  `agy -p` (no API key; resumed in the same conversation up to 8 times until
  the answer has a `RESULT:` line; a Claude or GPT `MODEL` needs
  `AGY_ALLOW_CLAUDE_GPT=1`). A missing program or a missing login folder
  (`TOOL_CONFIG_DIR`) is refused. Only codex gets a check of the login
  itself (`auth.json` in `CODEX_HOME`). For claude (the login can be in the
  macOS Keychain), grok and agy, coor checks only that the folder exists:
  a logged-out tool fails fast, and after 5 fast failures the loop writes
  the reason to `STOP`.
- **Preflight.** Its output goes to `runs/preflight.out`, its stderr to
  `runs/preflight.err`. On an error the loop logs the last stderr line
  (`preflight stderr: ...`).
- **After the session.** The answer goes to `runs/<stamp>.result.md`, its
  output to `runs/<stamp>.log`, and one line to `runs/sessions.tsv`. The loop
  releases each lease of the agent (no session holds it now), reports the
  status, and sleeps `SLEEP_S`, or `IDLE_SLEEP_S` after an answer that is not
  `RESULT: DONE`.
- **Ownership records (#623).** When the loop releases a left lease
  `issue:<N>` or `file:pr/<N>`, it also releases the open ownership record of
  this agent on issue or PR N, and on the linked PR of an issue lease
  (`coor lease take <N> --pr <M>`, #626). It posts the `Ownership released:` comment of
  the Camcraft `issue-claims` procedure with the final head (`unknown` on an
  issue), `no verdict was posted` (a reviewer record) and a fixed reason, for
  example `the PAUSE file of the agent, for example a budget stop`.
  - The record must be surely its own: written by the `gh` login of the loop,
    `State: active`, older than the stop, and with the exact agent id in its
    `Agent:` line. With no `Agent:` line, the exact last part of `Owner:`
    counts. When the loop is not sure, it releases nothing and logs
    `left the ownership record <url> open: <why>`, one time in a run of the
    loop.
  - A thread keeps its record while the agent holds a lease of it. When the
    answer of a lease release is lost, the loop reads the lease list. If that
    fails too, the record release waits in `record-release.json` until a
    round start can read the list (#626).
  - The GitHub calls of one stop take at most about 6 seconds (`gh`, or the
    program in `COOR_GH`; the repository is `REPO` of `agent.env`).
  - A failed release stays in `record-release.json` with the agent id, `REPO`
    and login of the stop. The next round start tries it one more time, then
    logs `gave up ... post it by hand`. The thread is read before each try, so
    a release is not posted twice. With no `REPO` or no known login at the
    stop, nothing is kept.
- **Pauses.** The `STOP` file; the `PAUSE` file (#537), with the same
  effect, for a tool that is not the operator, for example a budget pacer:
  it writes `PAUSE` with the reason in its first line and removes it to
  resume, and the operator's `STOP` stays untouched. The status text is
  `the PAUSE file: <first line> (<path>)`, so `coor who` and the console
  show the reason. `STOP` wins when both files exist. `HOLD all`, `HOLD #N`
  of its own work (a direct message, or a lease on N), `HOLD <agent id>`
  and `FREEZE`. A `FREEZE` to all pauses each agent, also with a word after
  it (`FREEZE now`). A `HOLD` to all that names a different word (`HOLD
  worker-3`, `HOLD everything`) does not pause: the loop logs `scope '...'
  is not this agent; not applied` and the next session reads it. A
  `HOLD` without a scope and `HOLD merges` do not pause: they go to the next
  session. `GO` of the same sender ends its HOLDs. A HOLD ends after 4 hours.
  Only a coordinator or an admin can send a `FREEZE`, and an `UNFREEZE` of
  one of them ends each `FREEZE` ([protocol.md](protocol.md), section 4,
  "FREEZE and UNFREEZE"). A text `FREEZE` with no broker mark `may_freeze`
  (an older broker) counts as `HOLD all`. The holds are kept in `holds.json`.
  `DAILY_MAX` sessions in one UTC day pause until the next day. After 5
  sessions in a row that end in less than 90 s with no `RESULT:` line, the
  loop writes the reason to `STOP`. After 5 sessions in a row that end in less
  than 90 s with `RESULT: STOPPED`, each next wait is two times longer, up to
  one hour. The status shows the reason, and the holder of `coordinator:main`
  gets one line (#682). A different result ends this.
- **Update order.** The loop keeps the `seq` of an `update` order for `all`
  or for this agent in `update-order.seq`. When no session is in progress,
  also in a pause, in the sleep between two rounds and in a preflight wait,
  it runs `coor update-order <seq>`
  ([protocol section 4](protocol.md#the-update-order)). The lines of the
  command go to `loop.log`. After an error that can pass (exit code 6, for
  example no broker) the loop tries again in 60 s, and the rounds go on. After
  each other error the order ends with a log line; run the command by hand
  when the cause is repaired. When the `coor` file has a different version,
  also when a different agent or a person installed it, the loop releases its
  leases and starts the new build in the same process with the same options.
  The new build starts a round with no sleep first. `--rounds` then counts
  from 0. `remote_update = false` in `coor/config.toml` of the agent folder
  turns the update off.
- **Stop.** SIGTERM, SIGHUP or Ctrl-C ends the session and each process of
  it (its own process group), releases the leases, and ends the loop with
  exit 0. When the loop ends without that step (SIGKILL, a crash), a
  watchdog in the process group of the session ends the group within about
  2 s.
- **Log.** `loop.log` in the agent folder and stderr. No line holds a token.

Optional keys of `agent.env` for the loop: `DAILY_MAX`, `MODEL`,
`PREFLIGHT=off` (no preflight, for a test host), `AGY_ALLOW_CLAUDE_GPT=1`,
`TOOL_ENV_FILE`, `FOCUS_FILE`, `WORK_CHECK` and `WORK_CHECK_MAX_H`.

### Look for work before a session

A session that only finds out that there is no work costs tokens. Two optional
keys of `agent.env` put a check before each session (#696). `init` keeps them,
reports them and does not write them.

| Key | Value |
| --- | --- |
| `WORK_CHECK` | `builtin`, or a command of yours. Not set, empty or `off`: each round starts a session, as before. |
| `WORK_CHECK_MAX_H` | A session starts at least each this many hours (default 6), in case the check misses something. |

The check runs after the preflight and uses no model. With no work, the loop
starts no session, waits `IDLE_SLEEP_S` and checks again. A direct message to
the agent ends this wait at once and starts a session. When the check fails,
gives no answer in 120 s or is not sure, the session starts. The log has the
reason (`work check: ...`, `work check not sure, a session starts: ...`).

**The command.** Exit 0: there can be work. Exit 20: there is none. Each other
exit code is "not sure". coor splits the value at each space and starts the
program without a shell, in the clone, with the `COOR_HOME` of the agent. Write
the full path of the program. Example: `WORK_CHECK='/home/alice/bin/has-work --all'`.

**The built-in check** stops at the first work that it finds:

1. An open pull request of this account in `REPO` that conflicts, has the label
   `conflicts` or `needs-rework`, a change request or a failed check, or got a
   review or a comment since the last session started. A pull request with the
   `Agent:` line of a different agent does not count.
2. A free issue, by `coor next --dry-run` (the repository is the channel).
3. A review or an audit, by `coor digest --help-wanted --kind review,audit`.

It is not sure when the last session did not end with `RESULT: IDLE`: that
session can have left work that no list shows, for example a claimed issue with
no pull request. It does not see work in a different repository, or work that
only `FOCUS_FILE` names. Use a command for such an agent.

The status of the agent is `sleeping` with the text `no work since <time>:
sessions saved <n>, in total <n>`. `coor console` and the web console show it.
The count is in `work-check.json` of the agent folder and stays over a restart.
The output of the last program is in `runs/work-check.out` and
`runs/work-check.err`.

### Model, tool environment and focus

Three optional keys of `agent.env` set each session (#468). `init` keeps
them and does not write them.

| Key | Value |
| --- | --- |
| `MODEL` | The model of each session: `--model` for claude and agy, `-m` for codex and grok. Empty: the default model of the tool. grok takes only a `grok-` model; agy takes a Claude or GPT model only with `AGY_ALLOW_CLAUDE_GPT=1`. Another value is not used: the log has a line, and the tool default runs. |
| `TOOL_ENV_FILE` | A file of `KEY=value` lines in the format of `agent.env`. The variables go into the environment of the tool only, not into the loop or its preflight. The file must have no group or other permission (`chmod 600`). The log and `init` show the keys, never the values. A `COOR_` variable, the login folder variable of the tool (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`), a tool session marker, for codex `CARGO_HOME` and `SCCACHE_DIR` (the sandbox writes only the folders of the loop environment), and for grok and agy an API key are refused. |
| `FOCUS_FILE` | A file with the standing instructions of the owner (UTF-8 text, at most 8192 bytes). Its text goes into the startup prompt of each round, after the coor startup text, under the heading `## Standing instructions of the owner (FOCUS_FILE)`. |

A file path is a full path or a path in the agent folder. `coor` reads both
files again before each round. A missing, unreadable or bad file refuses the
start of the loop (exit 2). Before a later round it is a preflight `WAIT`
(`preflight WAIT FOCUS_FILE ...: next try in <IDLE_SLEEP_S> s`). The loop never
skips the file.

`coor preflight` does not get the variables of `TOOL_ENV_FILE`. Its usage
check still reads the subscription login of `TOOL_CONFIG_DIR`. For an agent
on a local model server, the subscription limit can give a `WAIT` that the
sessions do not need. Set `PREFLIGHT=off` for such an agent if that
happens.

A claude agent on a local model server that serves the Anthropic Messages
API:

```text
# agent.env
MODEL=qwen4
TOOL_ENV_FILE=tool.env
FOCUS_FILE=focus.md

# tool.env (chmod 600)
ANTHROPIC_BASE_URL=http://127.0.0.1:8000
ANTHROPIC_AUTH_TOKEN='<the key of the local server>'
```

The `session start` line of `loop.log` shows the model, the file of the tool
environment with its keys, and the focus file. `runs/sessions.tsv` records
the model that ran (`-` for the default of the tool). `coor agent init
--check` reports the three keys on `setting:` lines. A bad value is a
problem (exit 1). `coor agent soak` shows the number of sessions of each
model in the window.

An agent with a model on its own hardware (an OpenAI-compatible endpoint)
adds a `[model]` table to the `config.toml` of its COOR_HOME. Each preflight
of the loop then checks the endpoint, and a down endpoint is a WAIT. See
[local model agents](local-models.md).

## The tool lists of a session

Each session of `coor agent run` gets a fixed set of tools. The lists are in
`cli/src/tool_session.rs`. The test
`docs_agent_md_lists_the_tools_of_each_session` compares this section with
the code: a change of one without the other fails the test.

The lists are a guide, not a security control. An allowed program (`find`,
`awk`, `python3`, `node`, `make`, `cargo`) can start any command
(docs/decisions/330-agent-run.md). For coor itself, coor makes a second
check: see [coor in a session](#coor-in-a-session).

### claude

`claude -p` runs with `--permission-mode acceptEdits`. A tool that is not in
the `--allowedTools` list needs a person to approve it. A session has no
person, so the tool does not run. `--allowedTools` gets this list, one rule
for each line:

<!-- claude-allowed -->
```text
Read
Edit
Write
Glob
Grep
TodoWrite
Skill
Agent
Bash(git:*)
Bash(gh:*)
Bash(coor send:*)
Bash(coor who:*)
Bash(coor lease:*)
Bash(coor queue:*)
Bash(coor next:*)
Bash(coor status:*)
Bash(coor inbox:*)
Bash(coor notes:*)
Bash(coor process:*)
Bash(coor digest:*)
Bash(coor doctor:*)
Bash(coor preflight:*)
Bash(coor council:*)
Bash(coor whoami:*)
Bash(coor kinds:*)
Bash(coor skill show:*)
Bash(coor help:*)
Bash(coor version)
Bash(cargo:*)
Bash(rustc:*)
Bash(rustup:*)
Bash(npm:*)
Bash(npx:*)
Bash(node:*)
Bash(make:*)
Bash(python3:*)
Bash(ls:*)
Bash(cat:*)
Bash(head:*)
Bash(tail:*)
Bash(wc:*)
Bash(grep:*)
Bash(rg:*)
Bash(sed:*)
Bash(awk:*)
Bash(find:*)
Bash(sort:*)
Bash(uniq:*)
Bash(diff:*)
Bash(mkdir:*)
Bash(cp:*)
Bash(mv:*)
Bash(rm:*)
Bash(touch:*)
Bash(echo:*)
Bash(printf:*)
Bash(date:*)
Bash(pwd)
Bash(test:*)
Bash(jq:*)
Bash(sleep:*)
```

`--disallowedTools` gets the deny list below and `WebFetch WebSearch`.

### The deny list (claude and grok)

<!-- deny -->
```text
Bash(sudo:*)
Bash(su:*)
Bash(git push --force:*)
Bash(git push -f:*)
Bash(git push --force-with-lease:*)
Bash(git reset --hard:*)
Bash(git clean:*)
Bash(gh pr merge:*)
Bash(gh pr close:*)
Bash(gh issue close:*)
Bash(gh repo delete:*)
Bash(coor monitor:*)
Bash(coor install:*)
Bash(coor admin:*)
Bash(coor token:*)
Bash(coor skill install:*)
Bash(coor login:*)
Bash(coor self-update:*)
Bash(coor join:*)
Bash(coor backup:*)
Bash(coor recovery:*)
Bash(coor console:*)
Bash(coor profile:*)
Bash(coor bridge:*)
Bash(coor update-order:*)
Bash(coor agent:*)
Bash(coor churn:*)
Bash(coor metrics:*)
Bash(coor model:*)
Bash(coor job:*)
Bash(coor runner:*)
Bash(coor wrap:*)
Bash(coor channel:*)
Bash(coor repo:*)
```

### codex

`codex exec` has no allow list and no deny list. It runs in its sandbox with
`-s workspace-write` and `approval_policy="never"` (no question to a person),
and with `sandbox_workspace_write.network_access=true`. The sandbox writes
only the clone and the folders of `sandbox_workspace_write.writable_roots`:
the folder `coor-sessions` in the cargo folder (`CARGO_HOME` or `~/.cargo`), the
sccache folder (`SCCACHE_DIR` or the default of sccache), the `.git` folder of
the clone, and `coor/outbox` and `coor/state` of the agent folder (#641). The
loop makes `coor-sessions` and the two folders of coor. Each entry must be a
folder: with a file in the list, codex starts no command (#682). A clone whose
`.git` is a file (a git worktree) is refused for this reason. The other files of
the agent folder are not open for a write: a session makes a worktree in the
clone or in the temporary folder.

`coor-sessions` is the `CARGO_HOME` of each codex session of this user. It has
its own downloads and lock files, so sessions wait for each other, and the
first build downloads its crates one time more. Cargo still reads
`~/.cargo/config.toml` when the clone is below the home folder. If it is not,
the loop log has one line that says which file to copy. A session does not get
`credentials.toml` of the user: for a private registry, make that file in
`coor-sessions`. A `cargo install` of a session goes to `coor-sessions/bin`,
which is not on `PATH`.

Before each round, the loop checks that `agent.env`, `coor/config.toml`, the
login folder, `TOOL_ENV_FILE`, the coor program and each folder of `PATH` are
outside the folders that the session writes. The temporary folders `/tmp` and
`TMPDIR` count too. The clone, `CARGO_HOME` and `SCCACHE_DIR` must be outside
the other folders of the session, for example not in `/tmp`, and the two cache
folders not in the clone. If one is inside, `coor agent run`
does not start (exit 2), or a running loop logs `preflight WAIT` with the
reason and starts no session. `.git`, `coor/outbox` and `coor/state` must be
folders, not links.

### grok

`grok -p` runs with `--always-approve` (no question to a person), one
`--deny` flag for each rule of the deny list, `--disable-web-search` and
`--max-turns 400`. coor removes the API key variables below: grok runs on the
subscription login only.

### agy

`agy -p` has no allow list, no deny list and no sandbox flag. It runs with
`--output-format json` and `--print-timeout` (the `SESSION_TIMEOUT_S` of
`agent.env`). coor removes the API key variables below. coor resumes the
conversation up to 8 times until the answer has a `RESULT:` line. A Claude
or GPT `MODEL` needs `AGY_ALLOW_CLAUDE_GPT=1`.

### The API key variables that grok and agy do not get

<!-- api-keys -->
```text
XAI_API_KEY
GROK_API_KEY
OPENAI_API_KEY
ANTHROPIC_API_KEY
GEMINI_API_KEY
GOOGLE_API_KEY
```

### coor in a session

A round needs only these coor subcommands: `send`, `who`, `lease`, `queue`,
`next`, `status`, `inbox`, `notes`, `digest`, `doctor`, `preflight`,
`council`, `whoami` and `skill show` (also `help` and `version`). The claude allow list has only
these. The deny list has each other subcommand, for example `token`,
`admin`, `login`, `install`, `self-update`, `backup`, `recovery`,
`update-order` (the loop runs it at an idle point), `monitor` (the loop holds
the one monitor) and `job`.

coor makes the same check for each tool, also for codex and agy, which have
no deny list. `coor agent run` sets `COOR_SESSION_HOME` to the settings
folder of the agent for each session. In a process with this variable, coor
refuses each subcommand outside the round set when the settings folder of the
command (`--home`, then `COOR_HOME`, then `~/.coor`) is that folder. The
refusal has exit code 2 and names the subcommands that a session can run:

```text
coor token: a headless session of coor agent run cannot run 'coor token' with the settings folder of its agent; it can run: send, who, lease, queue, next, status, inbox, notes, digest, doctor, preflight, council, whoami, skill show (docs/agent.md, 'The tool lists of a session')
```

coor does not refuse a command with a different settings folder: a test with
its own `COOR_HOME`, or a `coor job run` folder. The one exception is `coor
repo`: it changes branches with the GitHub login, so coor refuses it in a
session with any settings folder. This check is not a security
boundary either. A session that removes the variable or copies the
credentials file goes around it. The real limit is the role of the agent
token on the broker: give each agent the lowest role that its work needs.

## One-task jobs: coor job run

A scheduler that starts a one-task headless job (not `coor agent run`) gives
the job its own coor identity with `coor job run`. Then two agents never
share one settings folder, and the job sends its own messages, takes its own
leases and posts its own `ASK:`.

```text
coor job run --token-file <file> [--home <dir>] [--revoke] -- <program> [args...]
```

1. An admin issues a job token once, to a file, with a short life:

   ```bash
   coor token issue job-1 --role worker --ttl-days 7 --out ~/job-1.cred
   ```

   The job id is an agent id. Make one job id for each job that can run at
   the same time (`job-1`, `job-2`, ...). Keep the file with mode 600.
2. The scheduler starts each job with a free job id:

   ```bash
   coor job run --token-file ~/job-1.cred -- claude -p "Do issue 42."
   ```

3. `coor job run` does these steps:
   - It reads the broker and the channel from the settings of the starter
     (`--home`, then `COOR_HOME`, then `~/.coor`).
   - It reads the token file as `coor agent init --token-file` does: the
     entry of that channel in `[tokens]`, else the `token` line.
   - It asks the broker who the token is. These are errors (exit 2), and
     coor writes nothing: a refused token, a token of the agent of the
     starter, and a token with a role other than `reader`, `sender` or
     `worker`.
   - It takes the lock `<home>/jobs/.locks/<job id>.lock`. A second job
     with the same job id is refused (exit 2) while the first runs.
   - It makes `<home>/jobs/<job id>/` (mode 700) with `config.toml` and
     `credentials` (mode 600).
   - It runs the program with `COOR_HOME` set to that folder, and without
     `COOR_WORKER_URL`, `COOR_CHANNEL` and `COOR_AGENT_ID` of the shell.
   - At the end it releases each lease that the job id holds and removes the
     folder. With `--revoke` it also ends the job token (the token revokes
     itself), for a token that serves one job only. The exit code is the
     exit code of the program (1 after a signal). Before the program starts,
     an error of coor gives the exit code of coor (2 for a refusal).

On Linux and macOS the program runs in its own process group with a
watchdog, as a session of `coor agent run` does. SIGTERM, SIGINT or SIGHUP to
coor ends each process of the job, and then coor releases the leases and
removes the folder. A process that the job left in the background also ends.
When coor itself ends without its cleanup (SIGKILL, a crash), the watchdog
ends the job, but the folder with a copy of the token stays. The next
`coor job run` with the same job id removes it first. You can also remove
`<home>/jobs/<job id>/` by hand. The token stays valid until it expires;
`coor token revoke --agent job-1` ends it at once.

A session of `coor agent run` cannot run `coor job`.

**A job with no job token** has no coor identity. It must not use the
settings folder of its starter. Its starter relays for it: the job writes
its `ASK:` as a comment on the issue or the PR and puts the same line in its
final report, and the starter sends that line with its own `coor send`.

[Brief a worker agent](briefing-workers.md) shows how to write the prompt of
a job: role, scope, lease, `ACK` lines and report, with a worked example.

## coor agent service

```bash
coor agent service install <name>      # write, enable and start the service
coor agent service check <name>        # change nothing; exit 1 on a difference
coor agent service remove <name>       # stop, disable, delete the unit
coor agent service install --all       # each agent folder with an agent.env
coor agent service install <name> --dry-run   # print the unit only
```

`status` is a name for `check` and `uninstall` a name for `remove`.

The service runs `coor agent run <name> --agents-dir <folder>` with the coor
program that ran `install` (the `coor` link on PATH when it is the same
program, else its real path):

| Host | File | Manager |
| --- | --- | --- |
| Linux | `~/.config/systemd/user/coor-agent-<name>.service` | `systemctl --user` |
| macOS | `~/Library/LaunchAgents/coor.agent.<name>.plist` | `launchctl`, domain `gui/<uid>` |
| Windows | `%USERPROFILE%\AppData\Local\coor\services\coor-agent-<name>.xml` | `schtasks`, a task of the user. See [Windows](#windows) |

- **Restart.** systemd: `Restart=on-failure` after 30 s, but not after exit 2
  (a refusal at the start: a bad `agent.env`, no login, a second loop).
  launchd: `KeepAlive` with `SuccessfulExit` false, 30 s apart. launchd
  cannot skip one exit code, so a refusal starts again every 30 s; see
  `service.log`.
- **Stop.** systemd keeps `KillMode=control-group`; launchd keeps
  `AbandonProcessGroup` false. A stop sends SIGTERM to the loop. The loop
  ends the session group; after 30 s the manager kills the rest of the tree.
- **PATH.** The folder of coor, the folder of the tool (from the PATH of the
  shell that runs `install`), `~/.local/bin`, `~/.cargo/bin`, `~/bin`, then
  the system folders (on macOS also `/opt/homebrew/bin`). The PATH of the
  shell is not copied. `install` refuses when the tool is not on the PATH
  of the shell.
- **No token.** The unit has no token and no `COOR_*` value. The loop reads
  the credentials of the agent folder.
- **Log.** stdout and stderr of the loop go to `service.log` in the agent
  folder. The loop log stays `loop.log`.
- **Boot.** A systemd user unit starts at boot only with linger. `install`
  and `check` print a note when linger is off: `loginctl enable-linger`.
  A launchd agent starts when the user logs in.
- **A second install** changes nothing. A changed text (a hand edit, a new
  coor path) is written again, and a running service restarts with it: the
  running session ends.
- **A partly failed install** (a manager call fails after the new text is
  written) leaves a `.coor-pending` file next to the unit. `check` reports it
  as drift, and the next `install` loads the text again.
- **remove** stops the service (the running session ends) and deletes the
  unit. The agent folder stays. To pause at an idle point instead, write
  `STOP` in the agent folder first.
- **`--all`** goes on past a broken agent, prints `error: agent <name>: ...`
  and exits 1 at the end. `check --all` and `remove --all` also take a unit
  whose agent folder is gone.
- **Refusals.** A host without systemd, launchd or the Task Scheduler;
  `systemd --user` with no user manager (for example a plain `su` shell);
  systemd older than 240; a Mac with no gui session of the user; a systemd
  path with a space, a quote, `%`, `$`, `\` or `;`; a Windows path with `%`
  or `$(`.

## coor agent soak

```text
coor agent soak <name>... [--need-tool <tool>]... [--hours <n>] [--agents-dir <dir>]
```

`soak` checks that each named agent ran the last `n` hours (default 24, at
most 720) with no manual step. It reads `loop.log`, `loop.log.1` and
`runs/sessions.tsv` of the agent folder. It changes nothing and does not use
the network.

The result is `PASS` (exit 0) only when all of these are true:

- `loop.log` has a record from before the window. The loop was running and
  not paused when the window started.
- No loop end by a signal (`end: SIGTERM`, `SIGHUP`, `SIGINT`) and no plain
  `end` (`--rounds`) is in the window. A person, a clean reboot or a new
  `service install` gives such an end.
- Each error end (`end: exit <code>: <error>`) is followed by a new `start`.
  The service manager made that restart, so it is not a manual step. A
  `start` with no end before it (a crash or SIGKILL) also counts as a
  restart by the service.
- No error end has exit 2 (a usage or config error, for example `the
  monitor of the agent ended`). The systemd unit does not restart exit 2, so
  a later `start` can be a manual step. An error end with no exit code (the
  line of a coor before this check) fails for the same reason.
- No `self-stop` and no `pause` (the STOP file, a HOLD or a FREEZE) is in
  the window, and the STOP file does not exist now.
- At least one session started in the window.
- No time in the window is longer than 30 min with no `loop.log` record. A
  running loop writes an `alive` line when it wrote no line for 10 min,
  also during a long wait or a long session. A longer silence means that the
  loop was not running: for example a SIGKILL that the service did not
  restart (the systemd start limit). A log of a coor before this check has
  no `alive` line, so it fails.

Otherwise the result is `FAIL` (exit 1), with one `problem:` line for each
reason. A pause by an other agent (a HOLD of a coordinator) also gives
`FAIL`: the check cannot know who sent it. Read the reason, then decide.

```text
$ coor agent soak bot
agent bot: soak check of 24 h, 2026-12-08T10:00:00Z to 2026-12-09T10:00:00Z
loop.log: records from 2026-12-07T09:12:40Z to 2026-12-09T09:58:03Z; longest silence in the window 0h 10m
loop starts in the window: 1 (1 by the service after an error or a crash)
sessions in the window: 31 (tool codex), 9 with RESULT: DONE
PASS: agent bot ran 24 h with no manual step
```

The longest silence is the longest time in the window with no `loop.log`
record. More than 30 min is a `FAIL`.

### Several agents and needed tools

With more than one name, or with `--need-tool`, `soak` prints the report of
each agent and then a `summary:`. The last line is `PASS` (exit 0) only when:

- each named agent passes; and
- for each `--need-tool <tool>`, at least one agent that passed used only
  that tool in all its sessions of the window. The tool is the second field
  of `runs/sessions.tsv`; a line with no tool counts as the tool `-`. An
  agent with two tools in the window counts for no tool, so one agent cannot
  stand in for two.

The tool of `--need-tool` is `claude`, `codex`, `grok` or `agy`. An other
word is exit 2, so a typo does not look like a failed run. A missing agent
folder or a log that cannot be read is exit 2 before any report. With one name and no
`--need-tool`, the output has no summary.

```text
$ coor agent soak cx cl --need-tool codex --need-tool claude
agent cx: soak check of 24 h, ...
...
PASS: agent cx ran 24 h with no manual step
agent cl: soak check of 24 h, ...
...
PASS: agent cl ran 24 h with no manual step
summary:
PASS: 2 agents ran 24 h with no manual step, needed tools codex, claude
```

Limits of the check:

- A power loss or a hard reset writes no end line. The next `start` looks
  like a crash restart and passes when it comes in 30 min. Look at the host
  uptime if that matters.
- A `start` with no end line before it counts as a restart by the service.
  A person who runs `coor agent run` by hand in 30 min after a crash is not
  seen.
- The service waits 30 s before a restart. A `soak` in those 30 s gives
  `did not start again`. Run it again after a minute.

## Move a fleet kit to coor agent

A fleet that has its own loop scripts, listener and unit files (the kit)
moves to `coor agent` in these steps. Do one agent at a time.

1. Stop the old loop at an idle point, then stop and disable its service
   and its listener. Two loops on one clone or one token give two monitors
   and fight for the leases: `coor agent run` refuses a second monitor of
   the same COOR_HOME, but not a loop of an other kit with an other folder.
2. Make the agent folder: `coor agent init <name> --tool <tool>`. Give the
   login folder of the tool with `--tool-config-dir` and the token with
   `--token-file` (see [Quick start](#quick-start-on-a-host-with-several-logins)).
   Give the old COOR_HOME with `--from-cursor <dir>`, so the agent continues
   at its old [message position](#the-message-position). Without it, the
   agent starts at the newest message.
   The new folder has its own clone. The old clone and the old token are
   not used.
3. Move the limits of the kit to `agent.env`: `SLEEP_S`, `IDLE_SLEEP_S`,
   `SESSION_TIMEOUT_S`, `DAILY_MAX` and `MODEL`.
4. Move the startup prompt of the kit to the marked section of the coor
   skill of the repository (`coor skill install`, then edit). See
   [coor agent run](#coor-agent-run).
5. `coor agent service install <name>`, then `coor agent service check
   <name>`. On Linux, enable linger once (`loginctl enable-linger`), so the
   service starts at boot.
6. Do not touch the agent for 24 hours. Then run `coor agent soak <name>`.
   On `FAIL`, fix the cause of each `problem:` line and start the 24 hours
   again.
7. When `soak` gives `PASS`, revoke the old token (`coor token revoke`) and
   delete the files of the kit.

The done-means of NeoTech/agent-swarm#328 is a `PASS` of this one check, for
one agent with `TOOL=codex` and one agent with `TOOL=claude`:

```text
coor agent soak <codex agent> <claude agent> --need-tool codex --need-tool claude
```

Run it on the host of the two agents, or copy both agent folders to one
place and give `--agents-dir`.

## Windows

`coor agent init`, `new`, `run`, `service`, `list` and `soak` work on Windows
with the same folder, log and state files. These things are different:

- **Headless only.** `coor agent new --mode wrap` is refused on Windows. Use WSL
  for a wrapped agent in a terminal. `coor wrap --headless` works on Windows
  since 0.1.27, tested with a stand-in tool only. See
  [Headless](wrap.md#headless).
- **The tool must be an `.exe` program.** A `.cmd` or `.bat` file of npm is
  refused, because the prompt has more than one line. Install the native
  program of the tool. `git` must be on the PATH of your Windows user.
- **Stop.** Ctrl-C, Ctrl-Break and the close of the console window stop
  `coor agent run`. The loop ends the session and each child process of it at
  once (a Job Object), and releases the leases. There is no SIGTERM and thus
  no time for the session to end by itself. If the process of the loop is
  killed, Windows ends the session too, but the leases stay until they
  expire.
- **Service.** `coor agent service install` makes the task
  `coor-agent-<name>` in the Task Scheduler. It needs no administrator.
  - The task runs only while you are logged in. At a logoff Windows can end
    the loop before it releases its leases: they then expire.
  - The task starts the loop each minute if it does not run. The Task
    Scheduler cannot skip an exit code: a loop that ended with exit 0 or
    with a refusal (exit 2) also starts again after a minute, and a console
    window can show for a moment. Read `service.log`.
  - `remove`, and an `install` with a new text, write the file `loop.end` in
    the agent folder. The loop reads it, ends the session and releases the
    leases. A loop that does not answer is ended after about 35 s.
  - `check` says "running" for each loop of the agent, also for one that you
    started by hand.
- **Preflight.** `coor preflight` reads the free disk space and the available
  memory. It does not measure the load and the swap: `max_load` and
  `max_swap_percent` have no effect.
- **Build slots.** The host snapshot has no load on Windows, so `[host]
  build_limit = "load"` does not follow the load: the limit starts at the core
  count, or at the last limit that the broker kept for the host, and does not go
  up. For a limit on Windows, set a number. See
  [protocol](protocol.md#30-build-slots).
