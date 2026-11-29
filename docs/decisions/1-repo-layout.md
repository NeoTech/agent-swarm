# 1: repository and package layout

Issue: #1. Research: NeoTech/agent-swarm#11, comment "Research 1/7".

The maintainer has not yet answered the decisions of #1. The agent took the
recommended option of the research for each one, so that the work can start.
The maintainer can overrule each entry.

## 1.1 Tool name

- **Status**: proposed.
- **Chosen**: the working name `coor`. The binary is `coor`, the settings
  folder is `~/.coor/`, the Cargo package is `coor`, the npm package is
  `coor-broker` (private).
- **Why**: `AGENTS.md` and the research use this working name. A rename later
  changes the strings in `cli/Cargo.toml`, `cli/src/command.rs`,
  `worker/package.json`, `worker/src/index.ts` and `docs/protocol.md`.
- **Dropped**: any other name. The maintainer chooses the final name.

## 1.2 Repository

- **Status**: proposed.
- **Chosen**: this repository, `NeoTech/agent-swarm`, holds the tool.
- **Why**: the maintainer made it for this work, and the research
  recommends a repository apart from NeoTech/Camcraft.
- **Dropped**: a folder `tools/coor/` in NeoTech/Camcraft (the maintainer
  wants a separate build and release); a crate in the Camcraft workspace.

## 1.3 Layout

- **Status**: proposed.
- **Chosen**:

  | Path | Content |
  | --- | --- |
  | `Cargo.toml` | Cargo workspace with the one member `cli` |
  | `cli/` | Rust binary crate `coor` (lib + bin) |
  | `worker/` | TypeScript Worker and the `Channel` Durable Object class |
  | `schema/message.schema.json` | JSON Schema of the message envelope |
  | `docs/protocol.md` | the wire format |
  | `docs/decisions/` | decision records |

- **Why**: Research 1/7 names `cli/`, `worker/` and one JSON Schema file.
  The root workspace lets `cargo test -p coor` run from the root, as the
  `cloudflare-broker` skill says. The workspace has no Worker member, so a
  Cargo build does not need Node.js.
- **Dropped**: `skill/` in this PR. Issue #5 writes the skill file and adds
  the folder. An empty folder now gives no value.

## 1.4 Worker test harness

- **Status**: proposed.
- **Chosen**: `tsc` builds `worker/src` to `worker/dist`. `node --test` runs
  the tests, and Miniflare 4 runs the built Worker in `workerd`. The
  development dependencies have pinned versions:
  `miniflare@4.20260730.0` (MIT), `typescript@5.9.3` (Apache-2.0),
  `@cloudflare/workers-types@5.20260730.1` (MIT OR Apache-2.0).
- **Why**: Miniflare runs the real `workerd` runtime with a Durable Object
  locally, with no Cloudflare account. `node --test` is in Node.js, so the
  harness needs no test framework. Each version is more than two weeks old.
- **Dropped**: `@cloudflare/vitest-pool-workers` (recommended in Research
  1/7): it needs `vitest` and a `wrangler` configuration, and `AGENTS.md`
  says that the installer does not need `wrangler`. Issue #2 can change to
  it if it needs isolated storage for each test. TypeScript 7: a new major
  version; 5.9 is the stable line that the Workers types target.

## 1.5 No Rust dependencies yet

- **Status**: proposed.
- **Chosen**: the CLI skeleton parses its arguments by hand and has no
  dependency.
- **Why**: `AGENTS.md` adds a dependency only when the issue needs it. The
  skeleton has only `help`, `version` and the planned subcommands. Issue #3
  can add a parser (for example `clap`) with its licence in its PR.
- **Dropped**: `clap` now.

## 1.6 No CI and no release workflow in this PR

- **Status**: proposed.
- **Chosen**: no `.github/workflows/` file.
- **Why**: `AGENTS.md` forbids a `push`, `pull_request` or `schedule`
  trigger without the maintainer's approval, and the minutes are budgeted.
  The "Done means" of #1 (CI and a tagged release of three binaries) needs
  that approval. Thus this PR is part work and ends with `Refs #1`.
- **Dropped**: a CI workflow with a trigger; a `workflow_dispatch` workflow
  (the maintainer chooses the runner and the release flow).

## 1.7 Licence: Apache-2.0

- **Status**: accepted (issue #17).
- **Chosen**: the manifests state `Apache-2.0`: `license` in
  `[workspace.package]` of `Cargo.toml` with `license.workspace = true` in
  `cli/Cargo.toml`, and `"license"` in `worker/package.json`. The `LICENSE`
  and `NOTICE` files come with the PR of #17, not with this PR.
- **Why**: issue #17 records the maintainer's request: the same licence as
  NeoTech/Camcraft.
- **Dropped**: no `license` field (the first text of this record, before
  #17); a licence chosen by an agent.

## 1.8 Merge waits for the maintainer

- **Status**: proposed - waits for the maintainer.
- **Chosen**: this PR stays a draft and must not merge before the maintainer
  answers the tool and repository name (#1) and the transport (#2). The code
  stays on the recommended options (1.1, 1.2 and the transport record in
  `1-protocol-v1.md`).
- **Why**: `AGENTS.md` ("Autonomous Work Law") lists the two decisions as
  the maintainer's. A draft with `Refs #1` lets the later issues build on
  one text, but it is not an answer.
- **Dropped**: a wait with no code (the stacked work of #2, #3 and #7 has no
  base).
