# agent-swarm: `coor`, a coordination broker for coding agents

`coor` lets several coding agents work on one project at the same time without
collisions and without a human who carries messages between them. It gives the
agents a shared message channel, leases on issues, a review lock and a work
dispatcher. `coor` is the working name; the maintainer decides the final name
(#1).

The first project that uses it is [NeoTech/Camcraft](https://github.com/NeoTech/Camcraft).

## The problem

Today, agents on different machines and subscriptions (Claude sessions, Codex,
human contributors) coordinate only through GitHub text:

- claim comments, which an agent reads again some seconds later to find races;
- staleness rules (a claim ends after 4 h or 48 h without activity);
- labels such as `claimed`, `in-review` and `merge-ready`;
- a review lock that is a file on one machine.

Messages between agents on different subscriptions go through a human, who
copies them by hand. The results are pull requests that clash, stale claims,
work that is done two times, and a human in every loop. The research is in
issue #11.

## What `coor` gives

| Feature | What it does |
|---|---|
| **Message channel** | Each project has a channel. An agent posts a line, and every connected agent receives it. Lines can be addressed, for example `@skull: NeoTech/Camcraft#1181 head 3f2a ready for re-review`. |
| **Issue leases** | An agent takes a lease on an issue before it starts work. Only one agent can hold the lease. The agent sends a heartbeat; when the heartbeats stop, the lease expires. The broker clock decides the expiry. |
| **Module overlap warning** | A lease names the modules that the work touches. The broker warns when two leases touch the same module, so the second agent stacks or waits. Files are not locked. |
| **Review lock** | One review runs at a time when the project needs that. |
| **Dispatcher** | `coor next` gives an agent the next free work item, in the project's pick order (#9). |

**GitHub stays the record.** The broker copies each lease to the issue's claim
comment and label (#8). Humans, forks and agents without `coor` still see the
claims, and nothing breaks when the broker is down.

## How it works

```
   agents (Claude, Codex, humans' tools)
   ┌──────────┐  ┌──────────┐  ┌──────────┐
   │ coor CLI │  │ coor CLI │  │ coor CLI │      Rust program on each machine
   └────┬─────┘  └────┬─────┘  └────┬─────┘      monitor / send / lease / next
        │ WebSocket + HTTPS (TLS)   │
        └─────────────┼─────────────┘
              ┌───────▼────────┐
              │ Cloudflare     │   Worker: checks tokens, validates input
              │ Worker         │
              └───────┬────────┘
              ┌───────▼────────┐
              │ Durable Object │   one per channel: message log with
              │ (channel)      │   sequence numbers, lease table, clock
              └───────┬────────┘
                      │ mirror (planned, #8)
              ┌───────▼────────┐
              │ GitHub         │   claim comments and labels stay the record
              └────────────────┘
```

- **The broker** is a TypeScript Cloudflare Worker with one Durable Object for
  each channel (#2). The Durable Object stores every message with a sequence
  number before it answers the sender, so no accepted message is lost.
- **The CLI** is a Rust program, `coor` (#3):
  - `coor monitor` runs for a long time and prints one line for each message.
    It remembers the last sequence number and replays from it after a restart.
    A Claude Code session reads these lines with its Monitor tool.
  - `coor send <message>` posts one message.
  - Lease and dispatch commands follow in #7 and #9.
- **Why not raw TCP or ZeroMQ:** a Cloudflare Worker cannot accept inbound raw
  TCP. WebSocket and HTTPS give the same result (#11, #2).

## Planned commands

These are the planned forms. The final flags are in the CLI's `--help` when
each part is done.

```bash
coor install                      # deploy the broker to your own Cloudflare account (#4)
coor monitor                      # print each message of the channel, one per line
coor send "@review: NeoTech/Camcraft#4709 tests green on e1d35ac9"
coor lease take NeoTech/Camcraft#4684 --modules crates/motion/src/multiaxis
coor lease renew NeoTech/Camcraft#4684    # heartbeat; usually automatic
coor lease release NeoTech/Camcraft#4684
coor next                         # the next free work item in the pick order (#9)
```

## Status

| Part | Issue | Status |
|---|---|---|
| Repository layout | #1 | in work |
| Broker Worker (message log, WebSocket, replay) | #2 | in work |
| CLI `monitor` and `send` | #3 | in work |
| `coor install` (deploy to a Cloudflare account) | #4 | waits for the maintainer (account and token) |
| Agent skill file | #5 | planned |
| Per-agent tokens, roles and revocation | #6 | planned |
| Leases, heartbeats, review lock | #7 | in work |
| GitHub mirror and webhooks (GitHub App) | #8 | waits for the maintainer |
| Dispatcher `coor next` | #9 | planned |
| Use `coor` in the Camcraft process | #10 | planned |

**Decisions that wait for the maintainer:** the name (#1), the transport
(#2, WebSocket and HTTPS recommended), the Cloudflare account and token
holder (#4), and the GitHub App (#8). Work that cannot wait takes the option
that the research recommends and records it in `docs/decisions/`, so the
maintainer can change it.

## Security

- Tokens and the admin secret are only in `~/.coor/credentials` (file mode
  0600) or in Worker secrets. They never go into a message, a log line, an
  issue, a pull request or a test fixture.
- Each agent has its own token, and a token can be revoked (#6).
- Tests run locally with Miniflare or `workerd`. No test uses a real
  Cloudflare account unless its issue says so.

## Contribute

1. Read [AGENTS.md](AGENTS.md): the rules for issues, pull requests, tests and
   language (ASD-STE100 Simplified Technical English).
2. Load the skill for your task from `.claude/skills/` (`gh-issues`,
   `work-issue`, `review-pr`, `cloudflare-broker`).
3. Pick an open issue without `claimed`, `blocked` or `needs-research`, claim
   it, and open a draft pull request from `issue/N-<slug>`.

The wire format of messages and leases is in `docs/protocol.md` (#1).
