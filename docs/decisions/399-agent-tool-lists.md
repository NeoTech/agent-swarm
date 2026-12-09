# 399: the tool lists of a session, the coor round set, one-task job identity

Issue: NeoTech/agent-swarm#399. Decided alone under the Autonomous Work Law.

## 1. The lists are in docs/agent.md, pinned by a test

Chosen: a section "The tool lists of a session" in `docs/agent.md` with one
fenced block for each list (`claude-allowed`, `deny`, `api-keys`), one rule
for each line. `docs_agent_md_lists_the_tools_of_each_session` reads the file
with `include_str!` and compares each block with `CLAUDE_ALLOWED`, `DENY` and
`API_KEYS`. For codex, grok and agy, the test checks that each limit flag is
in the session plan and in the document.

Why: the issue asks for a test that the document and the constants agree. A
generated document was dropped: the repository has no doc generator, and the
existing pattern (`docs/agent-reference.md`, `docs/console.md`) is a
document that a test reads.

## 2. The round set replaces `Bash(coor:*)`

Chosen: `send`, `who`, `lease`, `queue`, `next`, `status`, `inbox`, `notes`,
`digest`, `doctor`, `preflight` and `skill show`; also `help` and `version`.
The ten of the issue, plus:

- `next`: it takes the lease of the next free issue, as `lease take` does.
- `skill show`: the prompt tells the session to read the skill. `skill
  install` writes a process file and is denied.

Each other subcommand is in `DENY` (also `join`, `agent`, `console`,
`profile`, `bridge`, `churn`, `metrics`, `model` and the new `job`): a test
fails when a new subcommand is in neither list. `metrics` and `model` read
only, but a round does not need them; the smallest set is the safe default.

## 3. coor refuses the other subcommands itself

Chosen: `coor agent run` sets `COOR_SESSION_HOME` to the agent COOR_HOME for
each session. `main` asks `session_guard::refusal` before it runs a
subcommand: outside the round set, with the settings folder of the session,
coor exits 2 with the reason.

Why: codex and agy have no deny list, and the deny list of claude and grok
is a guide (decision 330). The guard covers the four tools with one rule.
The guard compares the settings folder of the command (`--home`, then
`COOR_HOME`, then `~/.coor`) with the session folder, so a test in the clone
that runs coor with its own `COOR_HOME` still works. When coor cannot find
the folder of the command, it refuses.

The guard checks each `--home` value of the line, because a subcommand
parser can keep the first or the last one. An empty `--home` means the
default folder, as in `settings::home_dir`.

Dropped: a refusal for each process with the variable (it breaks the tests
of this repository in a headless clone); a check of the agent id (a
different folder can hold the same token).

Limit: not a security boundary. A session can remove the variable. The
broker role of the token stays the real limit.

## 4. `coor job run` gives a one-task job its own identity

Chosen: `coor job run --token-file <file> [--home <dir>] -- <program>`. An
admin issues a job token (`coor token issue job-1 --role worker --ttl-days
7`). The command reads the broker of the starter, checks the token with the
identity route, takes a lock for each job id, makes `<home>/jobs/<job id>/`
(mode 700), runs the program with `COOR_HOME` set to it, releases the leases
of the job id and removes the folder. A folder that a killed job left is
removed by the next run with the same job id.

- The token role must be `reader`, `sender` or `worker`. A job does not get
  a role that manages tokens or the leases of other agents.
- The locks are in `jobs/.locks/`: an agent id cannot start with `.`, so a
  job id such as `x.lock` cannot collide with the lock of job `x`.
- On Unix the program runs in its own process group with the watchdog of
  `coor agent run` (`agent::signals::Group`). A signal to coor ends the
  group and then coor cleans up; the end of coor in any way ends the group,
  so a job never runs on without its lock.
- `--revoke` ends the token at the end with `POST .../identity/revoke` (a
  token can end itself, #254), for a token that serves one job. Without it,
  the token stays for the next job of the same job id.

Why: the issue proposes `coor job` or a documented `join` flow. `coor join`
needs the GitHub device flow (a person), and only an admin can issue a token
(docs/protocol.md, section 13). A job token that an admin issues in advance
is the only way with no person at job start. The token file rules are the
rules of `coor agent init --token-file` (#378).

Dropped:

- A token that the starter mints for the job: the broker has no route for
  it, and a worker that mints tokens is a new trust rule (effort:max).
- A folder in the system temp folder: other users can list it on some hosts.
  The folder of the starter is already private.
- A revoke at the end by default: a pool of job ids (`job-1`, `job-2`)
  reuses each token, and only an admin can issue a new one. The revoke is
  the option `--revoke`; the short `--ttl-days` and `coor token revoke
  --agent` are the other controls.

A job with no job token has no identity; `docs/agent.md` says that its
starter relays its `ASK:`.
