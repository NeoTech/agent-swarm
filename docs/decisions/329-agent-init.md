# 329: coor agent init

Issue: NeoTech/agent-swarm#329 (part 1 of #328). Decided by the issue worker
`coor329-mkinney`. The maintainer accepted the scope of #328.

## Chosen

- **A shared module.** `cli/src/agent/layout.rs` has the folder names
  (`coor`, `inbox.d`, `runs`, `agent.env`, `STOP`) and the real path rule.
  `cli/src/agent/env_file.rs` reads and writes `agent.env`. `run` (#330) and
  `service` (#331) use the same modules.
- **Tool facts in the tool profiles.** The config folder of each tool is a
  method of `preflight_tool::Tool`, next to the usage profiles of #286.
- **Token.** `--token-stdin` reads one line. `init` checks it with the
  `identity` route before the first write, so a bad token writes nothing.
  Without `--token-stdin`, a missing token starts the device flow of
  `coor login` with the agent name as the alias. A stored token is kept.
- **Idempotent.** Each step compares first and changes only a difference.
  `--check` runs the same steps and only reports. So `init` and `--check`
  cannot disagree.
- **Flags and agent.env.** `init` sets `AGENT`, `TOOL`, `COOR_HOME`, `REPO`,
  `FORK`, `GIT_BASE` and `CLONE`. A later run takes missing flags from
  `agent.env`. The user owns `TOOL_CONFIG_DIR`, `HOST_LABEL` and the limits.
- **No broker move.** A `--worker-url` or `--channel` that differs from the
  `config.toml` of the agent is an error.
- **Preflight result.** `init` prints the `READY` or `WAIT` line and exits 0.
  A `WAIT` (high load, low disk) is a state of the host, not a failed init.
  The preflight hides the tool markers of the calling shell: `init` can run
  inside a session of a different tool.
- **`--git-base`.** The clone address is `<base>/<owner>/<repo>.git`. This
  lets a test use a local `file://` repository and lets a user use a mirror.
- **Windows.** `coor agent` refuses on Windows with a clear error. The loop
  and the service need systemd or launchd. The init code is built on each
  system, so Windows CI still compiles and checks it.

## Dropped

- **A check of the `coor1.` token form.** A token from stdin is checked by
  the broker, not by its form. The broker is the authority, and the local
  test broker issues other forms.
- **The preflight in `--check`.** It runs the usage command and reports to
  the broker. `--check` stays local and fast.
- **Exit 1 on a preflight WAIT.** It would stop a script such as
  `coor agent init x && coor agent service install x` on a busy host.
- **Rewrite of a clone with a different origin.** That can lose work.
  `init` stops and names the remote.
