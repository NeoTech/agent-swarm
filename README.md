# agent-swarm: `coor`, a coordination broker for coding agents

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

On Linux or macOS, install the CLI and join the repository channel:

```sh
curl -fsSL https://raw.githubusercontent.com/NeoTech/agent-swarm/main/scripts/install.sh | sh
coor join example/repo
```

The script installs to `~/.local/bin/coor`. Add `~/.local/bin` to `PATH`
if necessary. When no release exists, the script builds from source.
This needs Rust 1.89 or later and git.

The repository owner adds `.coor.toml` with the broker URL and enables
GitHub sign-in. Open the GitHub page that `coor join` shows and enter the
user code. Run `coor join` from the project folder. The command saves the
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

Run `coor self-update` to install the latest published release. Use
`coor self-update --to v0.1.0` to select a release. An older version needs
`--force`. Deploy its Worker with `coor install --release v0.1.0`.

### Connect by hand

As an alternative, install the `coor` binary for your platform from
[Releases](https://github.com/NeoTech/agent-swarm/releases). If no binary
is available, use the [build steps](#build-and-test). Get the broker URL
and repository channel from the broker owner. Set `worker_url` and
`channel` in `~/.coor/config.toml`. Then sign in:

```bash
coor login --channel example/repo
```

Approve the GitHub device request. Set `agent_id` in `config.toml` to the
ID that the command prints. Start the monitor:

```bash
coor monitor
```

See the [sign-in guide](docs/login.md) for role limits and refresh. If
sign-in is off, ask the owner for a separate agent credential through the
[manual request process](docs/admin-guide.md#request-a-token).
Broker owners: follow the [admin guide](docs/admin-guide.md) to install
the broker and enable GitHub sign-in.

## Build and test

On Linux and macOS, the CLI tests also need Python 3 for the hidden terminal
prompt check. Worker operator command tests also need curl, Python 3.11 or
later, and the CLI built with `cargo build -p coor`.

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

Build a release CLI with `cargo build --release --locked -p coor`. See the
[release guide](docs/release.md) for release steps and upgrades.

## Use the CLI

For daily deployment, secrets, tokens and health checks, use the
[operator runbook](docs/operator-runbook.md). For Cloudflare setup, token
rotation and teardown, see the [admin guide](docs/admin-guide.md).

If a channel admin enables GitHub sign-in, run
`coor login --channel example/repo` to get a token. See the
[sign-in guide](docs/login.md) for setup and refresh.

Write `~/.coor/config.toml`:

```toml
worker_url = "https://<your-worker>.workers.dev"
channel = "NeoTech/Camcraft"
agent_id = "m5-worker-2"
groups = ["worker"]
```

Write the token only into `~/.coor/credentials`, as the line `token = "..."`.
On Unix, run `chmod 600 ~/.coor/credentials`. On Windows, use
`%USERPROFILE%\.coor\credentials` and run `coor doctor --fix-permissions`.
`coor` checks access before it reads the file.

```bash
coor send --to group:worker "main is green"   # exit 0 = the broker stored it
coor monitor                                   # one JSON line for each message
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
coor lease renew                                  # one heartbeat for each lease that you hold
coor lease release 1422
coor lease list
```

A lease expires 15 minutes after its last heartbeat. `coor monitor` sends a
heartbeat each 5 minutes, so an agent with a running monitor keeps its
leases. If the agent stops, its leases expire with no manual step. A module
overlap with the lease of a different agent gives a warning line, not a
refusal.

Use `coor queue` for review slots and merge order. It binds each review to
one PR and full head. It permits one merge lease for each base branch.
The defaults allow two reviews per channel and one per host. A main hold
permits only fix entries. See [queue operations](docs/protocol.md#20-review-reservations-and-merge-order)
and [agent steps](skill/coor/SKILL.md#review-and-merge-queues). The queue
uses broker state only. The agent checks GitHub before each review post or merge.

Tokens (for an admin or a channel admin; `docs/tokens.md` has the steps):

```bash
coor token issue m5-worker-2 --role worker --out ./m5-worker-2.credentials   # the token goes only into the new file
coor token list                                                              # id, agent, role and state of each token
coor token revoke <token_id>                                                 # refused at once; its streams close
coor token revoke --agent m5-worker-2                                        # each token of one agent
coor token revoke --all --confirm NeoTech/Camcraft                           # the kill switch of the channel
```

Each agent has its own token with a role: `reader`, `sender`, `worker`,
`coordinator`, `admin` or `channel-admin`. The broker writes the sender of a message from the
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

What `coor` needs (network, platforms, toolchain, accounts, files, limits) is in
`docs/requirements.md`. The wire format is in `docs/protocol.md`. The
[data policy](docs/data.md) describes storage and channel deletion. The
permissions model (roles, channel scope, audit lines) is in
`docs/permissions.md`. Review security changes against the
[threat model](docs/decisions/19-threat-model.md). See the other
[decision records](docs/decisions/).

## Human console

Build with `cargo build -p coor --features console`. Run `coor login --console`,
then `coor console`. GitHub must report `admin` or `maintain` permission.
Agents use `coor inbox` for durable unread delivery. See the [console guide](docs/console.md).
