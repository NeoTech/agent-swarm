# The --interactive convention

The setup commands of `coor` need many values, and a person runs them only
some times. These commands have a guided form with one flag,
`--interactive`, and one set of rules (#498). The commands that agents run
all day have no guided form.

## The rules

1. The flags are the interface. Each question has a flag. `--interactive`
   asks only for the values that the flags do not give.
2. No prompt starts by itself. Without `--interactive`, coor asks nothing,
   also on a terminal. A missing value is an error that names its flag and
   names `--interactive`.
3. `--interactive` needs a terminal on stdin and stdout. Without one, it is
   a clean error (exit code 2).
4. Before a write, the command shows a summary of the values and asks to
   confirm. `no`, an empty answer, the end of the input or Ctrl-C changes
   nothing.
5. coor never asks for a token, and never shows a token in a question, in
   the summary or in a log. A token comes from a file, from stdin, from the
   GitHub sign-in or from the stored credentials.
6. One shared prompt module, `cli/src/prompt_ui.rs`, asks the questions. It
   reads only the stdin reader that `main` gives the command. A second
   reader of stdin waits for ever (#497).
7. An agent session cannot use the guided form: the deny list of a session
   has the command (`Bash(coor agent:*)`, `Bash(coor join:*)`,
   `Bash(coor install:*)`, `Bash(coor admin:*)`, `Bash(coor token:*)`,
   `Bash(coor runner:*)`; `cli/src/tool_session.rs`).

## The commands

| Command | Issue | What it asks |
| --- | --- | --- |
| `coor agent new <name> --interactive` | #497 | the mode, the tool, the channel when you have no coor settings, the senders of a new `[wrap]` table |
| `coor join --interactive` | #496 | the repository, the settings folder, sign in again or keep the stored token, the agent name suffix, the role limit, the host label, the first agent |
| `coor agent service [install\|check\|remove] --interactive` | #498 | the service action (when omitted), the agent name or `all` |
| `coor install --interactive` | #498 | the Cloudflare account (when more than one entry exists), the Worker name, the source (`bundle`, `release` or `rollback`; `rollback` is refused with `--force`) |
| `coor admin [cloudflare\|login] --interactive` | #498 | the setup group (when the flags fit both groups), the action, the Cloudflare account, whether to revoke the bootstrap token on `init`, the Worker name and teardown confirmation, or the channel on `login on\|off\|status` |
| `coor token issue --interactive` | #498 | the agent id, the role, the new output credentials file, the optional owner login and audit reason |
| `coor runner add --interactive` | #498 | the labels, the unpacked runner directory |
| `coor runner labels --interactive` | #498 | the runner name, the change (`add`, `remove` or `set`), the labels |

## coor join --interactive

The first setup of a person on a new host has three steps:

```sh
curl -fsSL https://raw.githubusercontent.com/NeoTech/agent-swarm/main/scripts/install.sh | sh
coor join --interactive
coor agent new <name> --interactive
```

`coor join --interactive` shows what it finds before each step:

- `tools:` the programs `claude`, `codex`, `tmux`, `git` and `gh` that are
  on `PATH` or not. A missing program is information, not an error.
- `broker:` the broker and the channel from `.coor.toml`, or from
  `--worker-url`.
- `version:` the version of `coor` against the broker (`/health`). An older
  `coor` gets the line `run coor self-update --to <tag>`.
- `settings:` what the settings folder holds. With settings of this channel
  and a stored token, it asks if you want a new GitHub sign-in. `no` keeps
  the stored token (`--keep-token`).
- `host label:` the label of this host for `coor metrics`, and where it
  comes from. An answer sets `[host] label` in `config.toml`
  (`--host-label`). coor checks the label before the sign-in.

Then it shows the summary and asks to confirm. After the join it prints
the `preflight:` line and the `doctor:` lines. A failed doctor gives exit
code 1. The `preflight:` line is the host part only (disk, load, memory,
swap; it runs host utilities such as `df`, and on macOS `vm_stat` and
`sysctl`, on `PATH`): the join starts no agent tool. The full check is
`coor preflight --tool <tool>`.

At the end it asks for the name of the first agent. A name starts
`coor agent new <name> --interactive` in the same process, with the same
terminal and the settings folder of the join (its broker and channel). An empty answer prints the line
`next: coor agent new <name> --mode wrap|headless`.

An access request that waits for an admin is a state, not a crash. The
output says that an admin must approve the request, and the exit code is 1.
coor writes nothing for the request. After the approval, run the same
command again: it signs in and continues.

Without `--interactive`, `coor join` keeps its output on stdout and its exit
codes. It prints the `tools:`, `version:`, `host label:`, `preflight:` and
`next:` lines on stderr after the join. These lines never change the exit
code.
