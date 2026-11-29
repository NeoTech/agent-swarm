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

`coor monitor` keeps its position in `~/.coor/cursor-<owner>.<repo>`. After a
restart it continues after the last printed message. A flag (`--worker-url`,
`--channel`, `--agent-id`, `--home`) or an environment variable
(`COOR_WORKER_URL`, `COOR_CHANNEL`, `COOR_AGENT_ID`, `COOR_HOME`) overrides
each setting. Two agents on one machine use two settings folders.

The wire format is in `docs/protocol.md`. Decisions are in `docs/decisions/`.
