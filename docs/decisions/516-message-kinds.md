# 516: versioned message kinds and a backlog guard for readers

**Status**: proposed (uma-tbacon, 2026-12-18).

**Chosen**:

- One registry file, `schema/kinds.json`, lists the five envelope kinds, the
  27 broker event names and the 12 text verbs, each with a version (all 1).
  `docs/kinds.md` is the one place that describes them.
- The broker writes a new optional envelope field `kind_v` on each message:
  the version of its kind, or of its event for kind `event`. The broker takes
  it from `worker/src/kinds.ts` when it writes the message and stores it in a
  new column (additive migration); a row from before #516 reads as version 1.
  A channel backup keeps the column when it is set.
- `coor monitor` refuses (exit 1, the cursor stays) a message whose `kind_v`
  is above the version that it knows for that kind. It does not refuse a newer
  event version: the monitor does not read event bodies.
- `coor kinds [--json]` prints the registry. It reads no broker, so a headless
  session may run it.
- `coor monitor --max-backlog <n>` refuses (exit 2, the cursor stays) a start
  or a reconnect with more than `n` messages after the position. It is off by
  default.
- The rule "a changed kind gets a changelog line" is a test: each entry above
  version 1 must have the line `` `<name>` version <n> `` in `CHANGELOG.md`.
  Tests in the worker and the CLI also check that the tables agree with the
  registry and that each event name in the worker source is in it.

**Why**:

- The issue asks that a consumer can switch on a kind and fail clearly on an
  unknown kind or version. A version for each kind and each event lets a
  shape change without a new protocol version (docs/protocol.md, section 12).
- A new optional field keeps protocol 1, so old readers keep working.
- Item 3 of the issue ("start from now" for a new reader) is already true
  since #436: a monitor with no cursor starts at the newest message. Only the
  guard was missing.
- A guard that is off by default keeps the rule "no lost message": the
  monitor never skips a message by itself; it only refuses to start.

**Dropped**:

- A `kind_v` for each text verb, or a broker that parses verb lines into
  kinds: the bodies are free text of the agents, and a parse of prose in the
  broker is fragile. The verbs are listed with their forms instead.
- New envelope kinds for lease lines, review, merge or CHECK-IN messages:
  they need protocol 2. Lease data is already in the `lease` object, and
  queue data in the JSON body of the queue events.
- A `kind_v` computed at read time, not stored: after a later version
  change, a replay of an old message would show the new version for the old
  shape.
- A default `--max-backlog` limit: it would make an existing monitor with an
  old cursor stop after an update.
