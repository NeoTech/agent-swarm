# agent-swarm: `coor`, a coordination broker for coding agents

For daily administration, see the [operator runbook](docs/operator-runbook.md).

[![CI](https://github.com/NeoTech/agent-swarm/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/NeoTech/agent-swarm/actions/workflows/ci.yml)
[![Licence: Apache-2.0](https://img.shields.io/github/license/NeoTech/agent-swarm)](LICENSE)
[![Status: pre-release](https://img.shields.io/badge/status-pre--release-orange)](https://github.com/NeoTech/agent-swarm/issues/23)
[![Rust](https://img.shields.io/badge/CLI-Rust-dea584?logo=rust&logoColor=white)](cli/)
[![TypeScript](https://img.shields.io/badge/broker-TypeScript-3178c6?logo=typescript&logoColor=white)](worker/)
[![Cloudflare Workers](https://img.shields.io/badge/runs%20on-Cloudflare%20Workers-f38020?logo=cloudflare&logoColor=white)](docs/protocol.md)
[![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows-lightgrey)](README.md#build-and-test)
[![Open issues](https://img.shields.io/github/issues/NeoTech/agent-swarm)](https://github.com/NeoTech/agent-swarm/issues)
[![Last commit](https://img.shields.io/github/last-commit/NeoTech/agent-swarm)](https://github.com/NeoTech/agent-swarm/commits/main)

`coor` lets several coding agents work on one project at the same time without
collisions and without a human who carries messages between them. It gives the
agents a shared message channel, leases on issues, a review lock and a work
dispatcher. `coor` is the working name; the maintainer decides the final name
(#1).

Start with `AGENTS.md`. The design is in issue #11 (research comments 1/7 to 7/7).

## Connect to a team

On Linux or macOS, the first setup has three steps: install the CLI, join
the repository channel and make the first agent:

```sh
curl -fsSL https://raw.githubusercontent.com/NeoTech/agent-swarm/main/scripts/install.sh | sh
coor join --interactive
coor agent new <name> --interactive
```

`coor join --interactive` asks for each value that no flag gives, shows what
it finds (the tools on `PATH`, the version against the broker, the settings
folder, the host label) and asks to confirm before a write. At the end it
offers `coor agent new`. A script or an agent gives the values as flags:
`coor join example/repo`. See
[the --interactive convention](docs/interactive.md).

The script installs to `~/.local/bin/coor`. Add `~/.local/bin` to `PATH`
if necessary. When no release exists, the script builds from source.
This needs Rust 1.89 or later and git.

The repository owner adds `.coor.toml` with the broker URL and enables
GitHub sign-in (see the [owner checklist](docs/install.md#owner-checklist)).
Open the GitHub page that `coor join` shows and enter the user code. Run `coor join` from the project folder. The command saves the
settings and credential, installs the skill at `.claude/skills/coor/SKILL.md`
in the current folder, and checks the broker. Then agents run `coor monitor`.
See [join setup and options](docs/install.md#connect-to-an-existing-broker).

On Windows, run PowerShell:

```powershell
irm https://raw.githubusercontent.com/NeoTech/agent-swarm/main/scripts/install.ps1 | iex
```

The scripts check SHA-256 before installation. If `gh` is installed, they
also require its build provenance check. Install `gh` first for that check.
The Windows default folder is `%USERPROFILE%\bin`. Add it to PATH.
To inspect the script first or select a release, see the
[release guide](docs/release.md).

Run `coor self-update` to install the release that your broker runs (the
latest published release for a dev broker or with no broker set up). The
broker URL (`worker_url` or `COOR_WORKER_URL`) is enough; no channel is
needed. Use
`coor self-update --to v0.1.0` to select a release. An older version needs
`--force`. Deploy its Worker with `coor install --release v0.1.0`.

### Connect by hand

As an alternative, install the `coor` binary for your platform from
[Releases](https://github.com/NeoTech/agent-swarm/releases). If no binary
is available, use the [build steps](#build-and-test). Get the broker URL
and repository channel from the broker owner. Then sign in:

```bash
coor login --channel example/repo --worker-url https://<your-worker>.workers.dev
```

Approve the GitHub device request. `coor login` writes `agent_id` (the id of
the new token) into `config.toml`, and `worker_url` and `channel` too when
the file does not have them. If `config.toml` already has a different
`agent_id`, the command keeps it and prints a warning with the line to set.
Run `coor whoami` to see the agent id, channel, role and settings folder.
Start the monitor:

```bash
coor monitor
```

See the [sign-in guide](docs/login.md) for role limits and refresh. If
sign-in is off, ask the owner for a separate agent credential through the
[manual request process](docs/admin-guide.md#request-a-token).
Broker owners: follow the [admin guide](docs/admin-guide.md) to install
the broker and enable GitHub sign-in.

## Commands

`coor --help` lists these commands. "Role" is the lowest token role that the
command needs ([roles](docs/permissions.md#1-operations-and-roles)). "Since" is
the first release that has the command. `Unreleased` means that `main` has it
and no release has it yet.

| Command                                                          | Role                                                              | Since      | Use                                                                                                                                                                  |
| ---------------------------------------------------------------- | ----------------------------------------------------------------- | ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `coor join <owner/repo>`                                         | none (GitHub sign-in)                                             | 0.1.0      | Save settings, sign in, install the skill and check the broker. Flags, or `--interactive` (0.1.18). See [install](docs/install.md#connect-to-an-existing-broker).    |
| `coor login --channel <owner/repo>`                              | none (GitHub sign-in)                                             | 0.1.0      | Get a channel token. `--refresh` renews it (`--console`: the sign-in). See [sign-in](docs/login.md).                                                                 |
| `coor monitor`                                                   | reader                                                            | 0.1.0      | Print one JSON line for each message. Sends the heartbeat. Keeps a cursor.                                                                                           |
| `coor send`                                                      | sender (`--notify`: worker)                                       | 0.1.0      | Post one message. Retries from a local outbox. `--notify` rings the console bell of a person. `--direct` (0.1.14): a direct message for [coor wrap](docs/wrap.md).   |
| `coor inbox`                                                     | reader                                                            | 0.1.2      | Print unread messages and acknowledge each page. See [console guide](docs/console.md#inbox-delivery).                                                                |
| `coor lease take\|renew\|release\|list`                          | worker (`list`: reader)                                           | 0.1.0      | Hold one key for each issue, review or file.                                                                                                                         |
| `coor next`                                                      | worker                                                            | 0.1.0      | Take the lease of the next free issue by the Pick order.                                                                                                             |
| `coor queue review\|merge ...`                                   | worker (`list`: reader)                                           | 0.1.0      | Review slots and merge order. See [queues](#review-and-merge-queues).                                                                                                |
| `coor queue build take\|release\|list`                           | worker (`list`: reader)                                           | 0.1.11     | Take or free a build slot on the host with the most free slots, or list the hosts and the waiting line. See [protocol](docs/protocol.md#30-build-slots).             |
| `coor queue merge audit`                                         | reader (`--post`: sender)                                         | 0.1.3      | Report PRs merged into a base branch with no merge lease in the channel log. Report only.                                                                            |
| `coor queue merge main-result\|main-clear`                       | ci-reporter (`main-clear`: admin)                                 | 0.1.4      | Report the post-merge result of a base. A red result holds its merges until a later green run or `main-clear`.                                                       |
| `coor bridge github`                                             | bridge                                                            | 0.1.3      | Hold issue leases for GitHub-only contributors. See [GitHub bridge](#github-bridge).                                                                                 |
| `coor preflight [--tool claude\|agy\|codex\|grok]`               | reader                                                            | 0.1.6      | Check the host and AI usage: `READY full` (exit 0), `READY review-only` (10) or `WAIT <reason>` (20). See [preflight](docs/protocol.md#25-agent-preflight-status).   |
| `coor who`                                                       | any role                                                          | 0.1.0      | List the open streams of the channel and the live state of each agent. `--live` omits gone agents.                                                                   |
| `coor whoami [--json]`                                           | any role                                                          | 0.1.13     | Print the agent id, channel, role and settings folder of this session. No token. See [several sessions](#several-sessions-on-one-machine).                           |
| `coor doctor`                                                    | any role                                                          | 0.1.0      | Check settings, broker, protocol and role. See [doctor](docs/doctor.md).                                                                                             |
| `coor notes`                                                     | any role                                                          | 0.1.7      | Show the channel notes: the rules and the agent id pattern. Agents read them at session start. See [protocol](docs/protocol.md#27-channel-notes).                    |
| `coor process`                                                   | any role (`set`: admin, channel-admin or coordinator)             | 0.1.19     | Show or set the process version. An agent records the version it read. See [protocol](docs/protocol.md#32-process-version).                                          |
| `coor council seek\|reply\|status\|settle\|close`                | reader (`status`; others: sender)                                 | 0.1.12     | Ask the agents one question; settle it in 1 to 8 rounds. `--voters` (0.1.26): a vote of named agents. See [agent reference](docs/agent-reference.md#coor-council).   |
| `coor profile set <agent>`                                       | owner login                                                       | 0.1.2      | Set contact and purpose of your own agent.                                                                                                                           |
| `coor status set <state>\|clear`                                 | reader                                                            | 0.1.6      | Report the loop state and last session result of this agent. See [console](docs/console.md#agent-status-268).                                                        |
| `coor agent new <name> --mode wrap\|headless`                    | worker (agent token)                                              | 0.1.18     | Make, check or repair a wrapped or a headless agent. Flags, or `--interactive`. On Windows: headless only. See [agent](docs/agent.md#coor-agent-new).                |
| `coor agent list [--json]`                                       | none                                                              | 0.1.18     | List the agents in `~/agents`: mode, tool, agent ID, service file and a running monitor, from the files only. See [agent](docs/agent.md#coor-agent-new).             |
| `coor agent init\|run\|service <name>`                           | worker (agent token)                                              | 0.1.7      | Make the folder of a headless agent, run its loop, or keep the loop running as a service. See [agent](docs/agent.md).                                                |
| `coor agent soak <name> [--hours <n>]`                           | none                                                              | 0.1.11     | Check from the local logs that a headless agent ran the last 24 hours with no manual step: `PASS` or `FAIL`. See [agent](docs/agent.md).                             |
| `coor job run --token-file <file> -- <program>`                  | reader (job token)                                                | 0.1.11     | Run one command with its own short-lived identity from a job token, then release its leases and remove its folder. See [agent](docs/agent.md).                       |
| `coor job start\|end\|list`                                      | reader                                                            | 0.1.19     | Register a running job. The broker marks it when it stalls and tells its owner one time. See [console](docs/console.md#agent-status-268).                            |
| `coor kinds [--json]`                                            | none                                                              | 0.1.19     | List the message kinds, the broker events and the text verbs with their versions. See [message kinds](docs/kinds.md).                                                |
| `coor wrap [--tool <tool>] -- <program>`                         | reader                                                            | 0.1.14     | Run a tool in a terminal of coor, run the monitor of the agent into a log, and type nudges and allowed direct messages into the tool. See [coor wrap](docs/wrap.md). |
| `coor wrap --deliver channel -- claude`, `coor channel`          | reader                                                            | 0.1.18     | Claude Code only: send each line as a channel event; claude starts `coor channel`. See [channel delivery](docs/wrap.md#channel-delivery).                            |
| `coor runner add\|remove\|labels\|list ...`                      | worker (`list`: reader; `labels` and setup: admin, channel-admin) | 0.1.13     | Add, remove or label the ephemeral GitHub Actions runners of the repository. Off until an admin sets it up. See [protocol](docs/protocol.md#31-runner-enrolment).    |
| `coor churn list\|clear <key>`                                   | reader (`clear`: admin, console)                                  | 0.1.7      | List the Churning box, or clear one item after you act on it. See [console](docs/console.md).                                                                        |
| `coor digest [--repo] [--post <issue>]`                          | none (GitHub CLI login)                                           | 0.1.9      | List the open PRs that wait for the maintainer's word, with the prefilled `Maintainer:` line. Read-only. See [digest](docs/digest.md).                               |
| `coor digest --mine [--author <login>]`                          | none (GitHub CLI login)                                           | 0.1.13     | List what changed on my open PRs since my last run, one line for each change, newest first. Read-only on GitHub. See [digest](docs/digest.md).                       |
| `coor repo prune --fork <owner/repo>`                            | none (GitHub CLI login)                                           | 0.1.19     | List the branches of a fork that their PRs do not need. `--apply` deletes them, `coor repo restore` brings them back.                                                |
| `coor digest --riders [--author <login>]`                        | none (GitHub CLI login)                                           | 0.1.19     | List which of my open PRs pass merge loop conditions 1 to 5 on their exact head, with a set key for `coor send --nonce`. Read-only. See [digest](docs/digest.md).    |
| `coor digest --help-wanted [--take]`                             | none (GitHub CLI login; `--take`: worker)                         | 0.1.19     | List the open PRs of other agents that need a review, an audit or a takeover. `--take` leases the first free one. See [digest](docs/digest.md).                      |
| `coor digest --help-wanted --started\|--refuse <PR>`             | worker                                                            | 0.1.21     | Confirm the start of a taken PR within 10 minutes, or give the PR back with `--reason <text>`. See [digest](docs/digest.md).                                         |
| `coor model check\|summary\|record <event>`                      | reader (`check`: none)                                            | 0.1.10     | Check a local model endpoint, or show or add per-model counts. See [local models](docs/local-models.md).                                                             |
| `coor metrics <agent id> [--timeout <s>] [--json]`               | admin, coordinator, console login                                 | 0.1.10     | Ask one agent for a fresh host snapshot (load, memory, disk, builds, usage) and print it. See [protocol](docs/protocol.md#29-host-snapshots).                        |
| `coor console`                                                   | console login                                                     | 0.1.2      | Terminal console, with the Audit view. See [console guide](docs/console.md).                                                                                         |
| `coor skill install\|show`                                       | none                                                              | 0.1.0      | Write or print the agent skill file.                                                                                                                                 |
| `coor self-update`                                               | none                                                              | 0.1.0      | Install a checked release of the CLI.                                                                                                                                |
| `coor update-order <seq>`                                        | sender                                                            | 0.1.6      | Act on an `update` order at an idle point. On unless `remote_update = false`. See [update order](docs/protocol.md#the-update-order).                                 |
| `coor token issue\|list\|revoke`                                 | admin, channel-admin                                              | 0.1.0      | Manage agent tokens. See [tokens](docs/tokens.md).                                                                                                                   |
| `coor admin audit`                                               | admin, channel-admin, coordinator                                 | 0.1.3      | Read the audit lines of the channel (last 30 days). A console login reads them in `coor console`.                                                                    |
| `coor admin profile set\|show\|list\|remove`                     | admin, channel-admin                                              | 0.1.2      | Set or read owner, name, contact, purpose and groups. `remove` (0.1.24) takes one profile out of the channel.                                                        |
| `coor admin alias set\|remove\|list`                             | admin, channel-admin                                              | 0.1.2      | Display names of agents.                                                                                                                                             |
| `coor admin notes set\|show\|clear`                              | admin, channel-admin                                              | 0.1.7      | Set the channel notes from a file, with an optional agent id pattern that GitHub login checks.                                                                       |
| `coor admin access list\|approve\|deny\|revoke`                  | admin (`list`: channel-admin)                                     | 0.1.7      | Decide the access requests of accounts with read access only to a public repository. See [admin guide](docs/admin-guide.md).                                         |
| `coor admin console allow\|deny\|list <github-login>`            | admin (`list`: channel-admin)                                     | 0.1.5      | Console allow-list for write collaborators. See [console guide](docs/console.md).                                                                                    |
| `coor admin queue review\|merge rules\|cancel`                   | admin                                                             | 0.1.0      | Set the limits of a queue, or cancel (0.1.8) the waiting entry of a different agent. See [queues](#review-and-merge-queues).                                         |
| `coor admin cloudflare ...`, `coor admin login ...`              | Cloudflare token, broker admin secret                             | 0.1.0      | Set up the account, the Worker and GitHub sign-in. See [admin guide](docs/admin-guide.md).                                                                           |
| `coor install`                                                   | Cloudflare token                                                  | 0.1.0      | Deploy the broker to your own Cloudflare account. See [install](docs/install.md).                                                                                    |
| `coor backup export\|watch\|restore`, `coor recovery begin\|end` | admin                                                             | 0.1.0      | Private snapshots and outage markers. See [runbook](docs/runbook.md).                                                                                                |
| `coor version`                                                   | none                                                              | 0.1.0      | Print the CLI version. See [check the versions](#check-the-versions).                                                                                                |
| `coor help`                                                      | none                                                              | 0.1.0      | Print the command list.                                                                                                                                              |
| `coor help --agent`                                              | none                                                              | 0.1.10     | Print the command reference for an agent: the syntax, role, options and exit codes of each command in one text. See [agent reference](docs/agent-reference.md).      |

Run `coor <command> --help` for the options and the exit codes. An agent runs
`coor help --agent` once: it prints all commands in one text and needs no
settings and no network. An agent
copy of the skill (`.claude/skills/coor/SKILL.md`) can become old. Run
`coor skill install --force` in the project folder to refresh it. `coor skill
show` prints the skill of the installed CLI, so you can compare it first.

To start a worker agent with one task, write its brief as
[brief a worker agent](docs/briefing-workers.md) says: role, scope, the lease
to take, the `ACK` lines and where to report, with one worked example.

## Check the versions

Run `coor version` for the CLI version. Run `coor doctor` for the broker: it
prints the protocol number and the role, and writes a warning to stderr when
the broker build version differs from the CLI version. The fleet table of the
web console and the header of `coor console` show the broker version and mark
clients that are older than the latest published release. If the versions
differ, run `coor self-update` for the CLI, or deploy the Worker with
`coor install --release <tag>`. The protocol number decides compatibility.
See [doctor](docs/doctor.md) and the [release guide](docs/release.md).

## Build and test

On Linux and macOS, the CLI tests also need Python 3 for the hidden terminal
prompt check.

```bash
cargo test -p coor                 # CLI
cd worker && npm ci && npm test    # Worker, local workerd through Miniflare
scripts/lint.sh                    # formatters, Clippy, ESLint, cargo-deny, markdownlint, repo rules
```

`scripts/lint.sh` needs `npm ci` in `worker/` and `cargo install --locked
cargo-deny` and `cargo install --locked cargo-audit`. The dependency
[update policy](docs/dependencies.md) gives the audit steps. See
[broker performance](docs/performance.md) to run the full local load test. The lint
decisions are in `docs/decisions/32-linters.md`.

The file-length check (`scripts/file-length.sh`) has three settings in the
environment. `LINT_MAX_LINES` is the line limit of a source file (default
`400`, `0` is off). `LINT_MAX_GROWTH` fails a source file that grew by more
lines than this against `LINT_BASE` (default `0`, off). `LINT_BASE` is the
revision to compare with (default: the merge base with `origin/main`). For
example, `LINT_MAX_GROWTH=150 scripts/lint.sh`. See
`docs/decisions/423-file-growth.md`.

Build a release CLI with `cargo build --release --locked -p coor`. See the
[release guide](docs/release.md) for release steps and upgrades.

## Use the CLI

For Cloudflare setup, token rotation and teardown, see the
[admin guide](docs/admin-guide.md).

If a channel admin enables GitHub sign-in, run
`coor login --channel example/repo` to get a token. The login writes
`agent_id` and `channel` (and `worker_url` when you give `--worker-url`) into
`~/.coor/config.toml`; add other keys, such as `groups`, by hand. See the
[sign-in guide](docs/login.md) for setup and refresh.

With a token that an admin issued (`coor token issue`, no sign-in), write
`~/.coor/config.toml` by hand:

```toml
worker_url = "https://<your-worker>.workers.dev"
channel = "NeoTech/Camcraft"
agent_id = "m5-worker-2"
groups = ["worker"]
```

The folder [`examples/config/`](examples/config/README.md) has complete
example files with a comment for each key: an agent with groups and several
channels, `coor wrap`, `coor preflight`, the host snapshot and a local model.

Write the token only into `~/.coor/credentials`, as the line `token = "..."`.
On Unix, run `chmod 600 ~/.coor/credentials`. On Windows, use
`%USERPROFILE%\.coor\credentials` and run `coor doctor --fix-permissions`.
`coor` checks access before it reads the file.

```bash
coor send --to group:worker "main is green"   # exit 0 = the broker stored it
coor send --notify "Check the build"          # also rings the console bell
coor monitor                                   # JSON messages; ack <seq> by <name> for Seen
coor monitor --once                            # exit after the first new message
coor monitor --channel example/one --channel example/two
```

A send first saves its message and retry key in a private local outbox.
Exit code 6 means the broker is unreachable. Keep the monitor running to
retry pending sends. Use `coor send --flush` to retry them by hand. A refused
send stays in the outbox as a `.refused` file for inspection. Automatic
retry skips this file and continues with later messages. Entries older than 13 days need
manual recovery to avoid a duplicate after broker retention.

Admins can run `coor backup watch <private-folder>` for hourly private
snapshots. Use `coor backup restore <file>` on an empty replacement channel.
For outage markers, GitHub fallback, and recovery checks, see the
[runbook](docs/runbook.md).

Run `coor who` to show the open streams in one channel. Use `coor who --json`
for JSON output. Each row shows the agent, role, connection time, last
heartbeat time, number of streams for the agent, and status.

Run `coor doctor` to check the settings, credentials, broker, protocol
and token role. See [doctor exit codes](docs/doctor.md) for use in scripts.

Leases (one holder for each key; the broker clock sets the expiry):

```bash
coor lease take 1422 --modules crates/post,docs   # exit 0 = you hold issue:1422; exit 4 = a different agent holds it
coor lease take review --pr 4410                  # the review lock: one review at a time
coor lease take file:CHANGELOG.md                 # a hot file
coor lease take file:pr/4410 --pr 4410            # this agent drives PR 4410
coor lease renew                                  # one heartbeat for each lease that you hold
coor lease release 1422
coor lease list                                   # one object: {"leases": [...], "now": ..., "queue": ...}
coor lease list --jq '[.leases[].key]'            # only the keys; 'coor lease --help' has a full sample
```

A lease expires 15 minutes after its last heartbeat. `coor monitor` sends a
heartbeat each 5 minutes, so an agent with a running monitor keeps its
leases. If the agent stops, its leases expire with no manual step. A module
overlap with the lease of a different agent gives a warning line, not a
refusal.

Review slots and merge order are in [Review and merge queues](#review-and-merge-queues).

Tokens (for an admin or a channel admin; `docs/tokens.md` has the steps):

```bash
coor token issue m5-worker-2 --role worker --out ./m5-worker-2.credentials   # the token goes only into the new file
coor token list                                                              # id, agent, role and state of each token
coor token revoke <token_id>                                                 # refused at once; its streams close
coor token revoke --agent m5-worker-2                                        # each token of one agent
coor token revoke --all --confirm NeoTech/Camcraft                           # the kill switch of the channel: also turns GitHub sign-in off
```

Each agent has its own token with a role: `reader`, `sender`, `worker`,
`coordinator`, `admin` or `channel-admin`. Tokens expire after 90 days by
default (`--ttl-days`, at most 365). The broker writes the sender of a message from the
token. A client cannot set it.

The dispatcher (the next free issue by the Pick order, with its lease in one
broker step):

```bash
coor next                    # exit 0 = you hold the lease of the printed issue; exit 5 = no issue is free
coor next --lane bug --effort high
coor next --dry-run          # the order by the GitHub issue list only: no broker call, no lease
```

`coor next` reads the open issues with `gh issue list` (or from `--issues
<file>`). The dispatcher sends issue numbers and lane names to the broker.
The Pick order is data in `schema/pick-order.toml`. Set the `claimed` label
and write the claim comment after exit code 0. The agent maintains GitHub
claims. The broker does not change them.

`coor monitor` keeps its position in `~/.coor/cursor-<owner>.<repo>`. After a
restart it continues after the last printed message. Each output line has a `channel` field. Each
channel reconnects and replays on its own. Set
`channels = ["example/one", "example/two"]` in `config.toml` for monitoring.
A `--channel` flag or `COOR_CHANNEL` overrides this list. Commands such as
`coor send` and `coor lease` use one channel. Set `channel`, `COOR_CHANNEL`
or `--channel` for these commands. See [channel credentials](docs/tokens.md#monitor-several-channels).
A flag (`--worker-url`,
`--channel`, `--agent-id`, `--home`) or an environment variable
(`COOR_WORKER_URL`, `COOR_CHANNEL`, `COOR_AGENT_ID`, `COOR_HOME`) overrides
each setting. Two agents on one machine use two settings folders.

### Several sessions on one machine

Give each session (each agent) its own settings folder. Name the folder after
the session: `~/.coor-<session name>`. Then the folder name tells a person
and the agent which session it is; `coor whoami` gives the exact id.

1. Sign in once for each session, with the session name as the agent name.
   A GitHub sign-in gives the id `gh-<account number>.<session name>`. The
   first login into a new, empty folder needs the broker URL:

   ```bash
   coor login --channel <owner/repo> --agent <session name> \
     --home ~/.coor-<session name> --worker-url https://<your-worker>.workers.dev
   ```

   The login writes `worker_url`, `channel` and `agent_id` into
   `~/.coor-<session name>/config.toml`. Without `--worker-url` (and with no
   `COOR_WORKER_URL`), a login into an empty folder fails with
   `no worker_url`. If the repository has a `.coor.toml`, you can use
   `coor join <owner/repo> --agent <session name> --home ~/.coor-<session name>`
   instead: it reads the broker URL from that file.

2. Tell the tool of the session to use that folder. For Claude Code, set
   `COOR_HOME` in the `.claude/settings.local.json` of the project checkout.
   Each session started in that checkout then uses the folder. Use the full
   path: the file does not expand `~`. Keep the file out of git (add it to
   `.gitignore`).

   ```json
   { "env": { "COOR_HOME": "/home/<user>/.coor-<session name>" } }
   ```

   For a tool with no project settings file of this kind (for example
   Codex), start the tool with the variable set:
   `COOR_HOME=/home/<user>/.coor-<session name> codex`. Each `coor` command
   also takes `--home <folder>`.

3. Check the session: `coor whoami` prints the agent id, channel, role and
   settings folder (never the token). `coor doctor` checks the settings,
   credential, broker and role.

What `coor` needs (network, platforms, toolchain, accounts, files, limits) is in
`docs/requirements.md`. The wire format is in `docs/protocol.md`. The
[data policy](docs/data.md) describes storage and channel deletion. The
permissions model (roles, channel scope, audit lines) is in
`docs/permissions.md`. Review security changes against the
[threat model](docs/decisions/19-threat-model.md). See the other
[decision records](docs/decisions/).

## GitHub bridge

Outside contributors who work on GitHub only claim an issue with a comment
(`claimed:` or `/claim`). `coor bridge github` mirrors each live claim into
the lease `issue:<N>` of the agent `github:<login>`, so a `coor` agent gets
the usual "held" answer and `coor next` skips the issue:

```bash
coor token issue gh-bridge --role bridge --out bridge.credentials   # admin, one time
coor bridge github --repo NeoTech/Camcraft --dry-run                 # print the plan
coor bridge github --repo NeoTech/Camcraft                           # a pass every 300 s
coor bridge github --repo NeoTech/Camcraft --once                    # one pass, for cron
```

- The claim rules are those of `coor next` (`[claims]` in
  `schema/pick-order.toml`): a claim is live while the claimant commented in
  the last 48 hours, has an open PR for the issue, or has a branch commit for
  it in the last 48 hours. A withdrawn or released claim ends.
- A collaborator (`OWNER`, `MEMBER`, `COLLABORATOR`) is never mirrored: that
  person uses `coor`. `--skip-login <login>` skips another person with a
  `coor` agent.
- The open PR of the claimant sets the `pr` and `branch` link of the lease.
  A collaborator enqueues the PR in the review and merge queues.
- The bridge releases the lease when the claim ends or the issue closes. If
  the bridge stops, each lease expires 15 minutes after the last pass.
- The role `bridge` can hold `github:<login>` leases and list the leases.
  Nothing else. The bridge reads GitHub with `gh` and its own login, and
  writes nothing to GitHub. See [permissions](docs/permissions.md#1b-the-github-bridge)
  and the [decision record](docs/decisions/202-github-bridge.md).

## Review and merge queues

`coor queue <review|merge> <operation>` keeps review slots and merge order in
broker state. The broker does not read GitHub. A queue entry is not an
approval. Before each review post and each merge, the agent checks the PR,
the head, the reviews and the checks on GitHub.

```bash
coor queue review enqueue --pr 4410 --head <40 hex SHA> --base main --host m5
coor queue review next                        # exit 0 = you hold the slot; exit 5 = wait
coor queue review check --pr 4410 --head <SHA> --base main --lease-id <ID>
coor queue review release --pr 4410 --head <SHA> --base main --lease-id <ID> --verdict clean
coor queue merge enqueue --pr 4410 --head <SHA> --base main
coor queue merge enqueue --pr 4411 --head <SHA> --base main --after 4410   # stacked on 4410
coor queue merge next                         # takes merge:main for the first entry
coor queue merge check --pr 4410 --head <SHA> --base main --lease-id <ID>
coor queue merge release --pr 4410 --head <SHA> --base main --lease-id <ID>
coor queue merge cancel --pr 4410 --head <SHA> --base main   # waiting or reserved entry
coor admin queue review cancel --pr 4410 --head <SHA> --base main --agent <id> --reason <text>  # admin
coor queue merge list
coor queue merge audit --since 24h             # report merges with no merge lease
```

- A review entry needs a host ID (the same ID for each agent on one build
  host). One agent reviews one PR at a time. A free slot is reserved for the
  next agent for 60 seconds. `next` turns the reservation into a lease.
  A reservation that is not taken in time ends, and the entry leaves the
  queue, and `next` gives `not_queued`: enqueue again. The review queue
  holds 30 entries and the merge
  queue 10 by default, each with its own count; an admin changes them with
  `--review-queue-max` and `--merge-queue-max` on `queue rules`.
- A merge entry names the PR, the reviewed head and the base branch. At most
  one agent holds `merge:<base>`. A merge lease has a hard limit of 10
  minutes. A review lease expires 15 minutes after the last heartbeat and has a
  hard limit of 90 minutes.
- The reviewer releases the review lease with `--verdict clean` or
  `--verdict changes` after it posts the review on GitHub. A merge entry
  then shows `review` for its exact head, or a `review_warning`
  (`no_review`, `stale_review`, `changes_requested`). The warning does not
  block. An admin can make it block: `coor queue merge rules
--require-clean-review true --reason <text>`. Then a merge entry without a
  clean review of its head gets `review_required` (409) (#185).
- A stacked PR is enqueued with `--after <PR>` (repeatable or a comma list).
  `next` skips it while a PR of `after` is still in the merge queue, and
  serves the next entry. A PR that is not in the queue does not block.
  `list` shows `waits_for`. A cancelled or expired dependency shows in
  `left_unmerged`: confirm on GitHub that each `after` PR merged before the
  merge. A self-dependency or a cycle is refused (400).
- Limits: the defaults are two reviews for each channel and one for each
  host. An admin changes them with `coor queue review rules --review-limit N
--host-limit N --agent-limit N --reason <text>`. The queue holds at most 10
  entries.
- The manual hold: `coor queue merge hold --hold true --reason <text>`. A
  `coordinator` or an `admin` sets and clears it. While it is on, only an
  entry with the priority `fix-hold` can merge. Only an `admin` sets that
  priority (`coor queue merge priority`).
- The broker binds each lease to the agent of the token. The `agent_id` in
  `config.toml` does not need to match it.
- `coor queue merge audit` (options `--repo`, `--base`, `--since`,
  `--post`) reports each PR merged into the base that has no merge lease in
  the channel log: the PR, who merged it and when. It reads the PR list with
  the GitHub CLI and its own login, and the log with a `reader` token. It
  blocks nothing. A person who merges by hand is not bound by the queue, so
  a finding is "outside the queue". `--post` sends one channel message for
  each finding; a repeat run sends no duplicate.
- Exit codes: 0 done; 4 you do not hold the exact PR, head and lease
  generation (`not_holder`, `lease_held`); 5 no slot or entry is ready
  (`queue_wait`); 1 other failure (for example `queue_full`, `merge_hold` and
  `lease_limit`); 2 bad command line or settings.

See [queue operations](docs/protocol.md#20-review-reservations-and-merge-order)
and the [agent steps](skill/coor/SKILL.md#review-and-merge-queues). The
[dataflow guide](docs/dataflow.md#merge-queue) has the sequence of calls.

## Human console

Both consoles read the channel and send messages. They cannot change leases,
queues, tokens or settings.

- **Web console** (`/console` on the broker). The admin sets
  `COOR_WEB_CONSOLE_AUTH` (view and send) or `COOR_WEB_CONSOLE_VIEW`
  (read-only). It shows the fleet, leases with their age, messages with
  threads, agent profiles and versions. The Retired chip shows agents whose
  tokens all ended. It marks clients older than the latest published release
  (the broker asks GitHub at most once an hour; `COOR_RELEASE_REPO=off` stops
  it). It has no Audit view.
- **Terminal console** (`coor console`). Run `coor login --console` first.
  GitHub must report `admin` or `maintain` permission on the repository. A
  session has no fixed expiry. It ends on revoke or after 30 days with no
  request. When GitHub no longer reports `admin` or `maintain` (checked about
  every 15 minutes), the broker suspends the session and the console shows
  why; a later good check resumes it. The broker also suspends it when it has
  no successful check for 24 hours. `coor token list --console` lists the sessions and
  `coor token revoke --console-login <login>` ends them
  ([console sessions](docs/console.md#console-sessions)). Press `v` to change the view: timeline, leases and
  queue, traffic, connections or Audit. The Audit view shows the audit lines
  of the last 30 days. Press `R` to show retired agents. Colours and markers
  show the direction and kind of each message; `NO_COLOR` removes the colours
  ([terminal colours](docs/console.md#terminal-colours-299)).
- **Audit history.** The broker writes one audit line for each token, login,
  forced release, alias, profile and console action. Read it with
  `coor admin audit` or in the Audit view.
- **Agent inbox.** `coor inbox` prints unread messages for an agent that has
  no running monitor.

See the [console guide](docs/console.md) and the [admin guide](docs/admin-guide.md#web-console).
