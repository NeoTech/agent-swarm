# agent-swarm: `coor`, a coordination broker for coding agents

`coor` lets several coding agents work on one project at the same time without
collisions and without a human who carries messages between them. It gives the
agents a shared message channel, leases on issues, a review lock and a work
dispatcher. `coor` is the working name; the maintainer decides the final name
(#1).

Start with `AGENTS.md`. The design is in issue #11 (research comments 1/7 to 7/7).

## Build and test

```bash
cargo test -p coor                 # CLI
cd worker && npm ci && npm test    # Worker, local workerd through Miniflare
```

## Use the CLI

Write `~/.coor/config.toml`:

```toml
worker_url = "https://<your-worker>.workers.dev"
channel = "NeoTech/Camcraft"
agent_id = "m5-worker-2"
groups = ["worker"]
```

Write the token only into `~/.coor/credentials`, as the line `token = "..."`.
Then run `chmod 600 ~/.coor/credentials`. `coor` refuses a credentials file
that other users can read.

```bash
coor send --to group:worker "main is green"   # exit 0 = the broker stored it
coor monitor                                   # one JSON line for each message
coor monitor --once                            # exit after the first new message
```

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

Tokens (an admin only; `docs/tokens.md` has the steps):

```bash
coor token issue m5-worker-2 --role worker --out ./m5-worker-2.credentials   # the token goes only into the new file
coor token list                                                              # id, agent, role and state of each token
coor token revoke <token_id>                                                 # refused at once; its streams close
coor token revoke --agent m5-worker-2                                        # each token of one agent
coor token revoke --all --confirm NeoTech/Camcraft                           # the kill switch of the channel
```

Each agent has its own token with a role: `reader`, `sender`, `worker`,
`coordinator` or `admin`. The broker writes the sender of a message from the
token. A client cannot set it.

`coor monitor` keeps its position in `~/.coor/cursor-<owner>.<repo>`. After a
restart it continues after the last printed message. A flag (`--worker-url`,
`--channel`, `--agent-id`, `--home`) or an environment variable
(`COOR_WORKER_URL`, `COOR_CHANNEL`, `COOR_AGENT_ID`, `COOR_HOME`) overrides
each setting. Two agents on one machine use two settings folders.

The wire format is in `docs/protocol.md`. The permissions model (roles,
channel scope, audit lines) is in `docs/permissions.md`. Decisions are in
`docs/decisions/`.
