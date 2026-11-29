# agent-swarm

`coor`: a coordination broker for concurrent coding agents (leases, heartbeats, message channel, dispatch).
A TypeScript Cloudflare Worker with one Durable Object for each channel, and a Rust CLI.

Start with `AGENTS.md`. The design is in issue #11 (research comments 1/7 to 7/7).

## Build and test

```bash
cargo test -p coor                 # CLI
cd worker && npm ci && npm test    # Worker, local workerd through Miniflare
```

The wire format is in `docs/protocol.md`. Decisions are in `docs/decisions/`.
