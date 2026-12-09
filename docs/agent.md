# coor agent: headless agents

`coor agent` makes and runs a headless coding agent on a Linux or macOS host.
It has three parts (NeoTech/agent-swarm#328):

| Command | State |
| --- | --- |
| `coor agent init <name>` | Available (#329). This page. |
| `coor agent run <name>` | Available (#330). See [coor agent run](#coor-agent-run). |
| `coor agent service install\|check\|remove <name>` | Available (#331). See [coor agent service](#coor-agent-service). |
| `coor agent soak <name>` | Available (#328). See [coor agent soak](#coor-agent-soak). |

A new contributor runs these commands:

```bash
coor join <owner/repo>
coor agent init <name> --tool codex
coor agent service install <name>
```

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

`--token-file` reads the `token = "..."` line of the file. The file must be a
regular file with mode 600. `init` checks the token with the broker before it
writes anything. Not with `--token-stdin` (give one of them). If you prefer
stdin, this keeps the token off the screen and the command line:
`sed -n 's/^token = "\(.*\)"$/\1/p' ~/bot.cred | coor agent init bot
--token-stdin`.

## coor agent init

```text
coor agent init <name> [--tool claude|codex|grok|agy] [--repo <owner/repo>]
                       [--fork <owner/repo>] [--token-stdin | --token-file <file>]
                       [--tool-config-dir <dir>] [--check]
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
     --out` wrote. `init` reads its `token` line and checks it as for
     `--token-stdin`. The file needs mode 600.
   - Without `--token-stdin` and `--token-file`: when the folder has no token for the channel,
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

`--tool-config-dir <dir>` sets `TOOL_CONFIG_DIR` to the real path of `<dir>`.
It replaces the value in `agent.env`, also for a tool that did not change. The
usage check of the preflight reads that login: `init` gives the folder to the
tool in its own variable (`CLAUDE_CONFIG_DIR` for claude, `CODEX_HOME` for
codex). The tools grok and agy have no known variable: the check runs in the
environment of your shell.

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
| `SESSION_BEAT_S` | seconds between two sends of the `session` status while a session runs (default 900, at most 3600; optional) | you |
| `MIN_FREE_DISK_GB` | the minimum free disk (default 5) | you |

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
  (exit 0 or 10: go; 20: wait `retry`), then start ONE headless session in the
  clone with a closed stdin. The prompt is the marked section of the coor
  skill (`.claude/skills/coor/SKILL.md` of the clone, else the skill built into
  coor). The new direct messages go to the session as
  `inbox.d/<stamp>.jsonl`.
- **The tools.** `claude -p` (CLAUDE_CONFIG_DIR, acceptEdits with allow and
  deny lists), `codex exec -C <clone> -s workspace-write` (CODEX_HOME,
  writable cargo, sccache, `.git` and agent folders, `-o` result file),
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
- **Pauses.** The `STOP` file; `HOLD all`, `HOLD #N` of its own work (a
  direct message, or a lease on N), `HOLD <agent id>` and `FREEZE`. A
  `FREEZE` to all pauses each agent, also with a word after it
  (`FREEZE now`). A `HOLD` to all that names a different word (`HOLD
  worker-3`, `HOLD everything`) does not pause: the loop logs `scope '...'
  is not this agent; not applied` and the next session reads it. A
  `HOLD` without a scope and `HOLD merges` do not pause: they go to the next
  session. `GO` of the same sender ends its HOLDs and `UNFREEZE` its FREEZE.
  A HOLD ends after 4 hours. The holds are kept in `holds.json`.
  `DAILY_MAX` sessions in one UTC day pause until the next day. After 5
  sessions in a row that end in less than 90 s with no `RESULT:` line, the
  loop writes the reason to `STOP`.
- **Stop.** SIGTERM, SIGHUP or Ctrl-C ends the session and each process of
  it (its own process group), releases the leases, and ends the loop with
  exit 0. When the loop ends without that step (SIGKILL, a crash), a
  watchdog in the process group of the session ends the group within about
  2 s.
- **Log.** `loop.log` in the agent folder and stderr. No line holds a token.

Optional keys of `agent.env` for the loop: `DAILY_MAX`, `MODEL`,
`PREFLIGHT=off` (no preflight, for a test host) and `AGY_ALLOW_CLAUDE_GPT=1`.

An agent with a model on its own hardware (an OpenAI-compatible endpoint)
adds a `[model]` table to the `config.toml` of its COOR_HOME. Each preflight
of the loop then checks the endpoint, and a down endpoint is a WAIT. See
[local model agents](local-models.md).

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
- **Refusals.** Windows; a host without systemd or launchd; `systemd --user`
  with no user manager (for example a plain `su` shell); systemd older than
  240; a Mac with no gui session of the user; a systemd path with a space, a
  quote, `%`, `$`, `\` or `;`.

## coor agent soak

```text
coor agent soak <name> [--hours <n>] [--agents-dir <dir>]
```

`soak` checks that an agent ran the last `n` hours (default 24, at most 720)
with no manual step. It reads `loop.log`, `loop.log.1` and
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

The done-means of NeoTech/agent-swarm#328 is a `PASS` of `coor agent soak`
for one agent with `TOOL=codex` and one agent with `TOOL=claude`.

## Windows

`coor agent soak` only reads files, so it also works on Windows (for
example on a log that you copied from a Linux host). The other `coor agent`
commands are not supported on Windows. The agent loop and its service need
systemd (Linux) or launchd (macOS). On Windows, `coor agent init` stops with
an error. Use WSL.
