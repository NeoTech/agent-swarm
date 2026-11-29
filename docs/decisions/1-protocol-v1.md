# 1: wire protocol version 1

Issue: #1. Research: NeoTech/agent-swarm#11, comments "Research 2/7" to
"Research 5/7". The protocol is in `docs/protocol.md`.

## Transport (decision of #2)

- **Status**: proposed - waits for the maintainer.
- **Chosen**: HTTPS for send and lease calls, WebSocket for the stream, one
  Durable Object for each channel. No raw TCP and no ZWS in version 1.
- **Why**: Research 2/7. A Worker cannot accept inbound public TCP. Spectrum
  (inbound TCP) is an Enterprise add-on. ZWS on the same object stays a later
  option.
- **Dropped**: raw `tcp://` zmq (not possible on a Worker); Spectrum (cost);
  a VM with libzmq (a server to keep).

## Group addresses use `group:`, not `role:`

- **Status**: proposed.
- **Chosen**: the address of a set of agents is `group:<name>`.
- **Why**: Research 5/7 uses "role" for the permission of a token (`read`,
  `send`, `lease`, `admin`). Research 3/7 uses "role" as an address. One word
  for one meaning: the address is a group, and a group gives no permission.
- **Dropped**: `role:<name>` as an address.

## Retry key `nonce`

- **Status**: proposed - waits for the maintainer.
- **Chosen**: a required client `nonce` on each send. The broker stores
  nothing for a second send with the same (`from`, `nonce`) pair, and
  answers with the first `seq`. The broker refuses a send without `nonce`
  (HTTP 400, `bad_request`).
- **Why**: the Prime Directive forbids a duplicated message. Without a key, a
  client that loses the answer must choose between a lost message and a
  duplicate. An optional key keeps a documented duplicate path. A change
  from optional to required after version 1 is not compatible and costs a
  version increment.
- **Dropped**: no retry key (duplicates on retry); an optional key (the
  first text of this record: a retry without the key gives a second
  message); a hash of the body as the key (two equal messages are legal).

## Channel key in lower case

- **Status**: proposed.
- **Chosen**: the Durable Object key is the channel name in ASCII lower case.
- **Why**: GitHub owner and repository names are not case-sensitive. Two
  agents that write `NeoTech/Camcraft` and `neotech/camcraft` must reach one
  log and one lease table, else two agents can hold one lease.
- **Dropped**: case-sensitive names.

## Lease keys and the review lock

- **Status**: proposed.
- **Chosen**: one lease table with keys `issue:<N>`, `review` and
  `file:<path>`. The review lock is the key `review` with the PR number. It
  has a hard limit of 90 minutes from the take.
- **Why**: Research 4/7 names the work, review and research lease kinds and
  the file locks for hot files. One table with one rule ("one holder for each
  key") gives one check against a double lease. The 90-minute limit keeps the
  rule of NeoTech/Camcraft `.claude/pr-review.lock`.
- **Dropped**: a separate lock service for files; a review lock that only
  heartbeats limit (a stuck session with a live monitor holds it for ever).

## Delivery to the reader is at least once

- **Status**: proposed.
- **Chosen**: `coor monitor` writes its cursor after it prints a line. After
  a crash it can print the last line again. The `seq` lets a reader drop it.
  The cursor is the last `seq` that the monitor processed: printed, or
  dropped by the `to` filter.
- **Why**: the Prime Directive puts "no lost message" first. A cursor written
  before the print can lose a line in a crash. A cursor that counts only
  printed lines starts a replay after each message for a different address,
  and those messages come back after a restart.
- **Dropped**: cursor before print (can lose a message); a cursor of the
  last printed `seq` (false replays).

## A lease take is one atomic read, check and write

- **Status**: proposed.
- **Chosen**: the broker reads, checks and writes a lease in one storage
  transaction, or in synchronous code with no `await` between the read and
  the write. Issue #7 pins it with a concurrent-take test.
- **Why**: the Cloudflare Durable Objects docs say that the input gate holds
  other events only during storage operations. A different `await` lets
  requests interleave. "One request at a time" was not the real guarantee.
- **Dropped**: reliance on the single thread of the object alone.

## The JSON Schema describes a stored message, with open objects

- **Status**: proposed.
- **Chosen**: `schema/message.schema.json` does not set
  `additionalProperties: false`. `body.maxLength` stays 8192 as an upper
  bound in characters, and the broker checks 8192 bytes of UTF-8. The schema
  requires `nonce` for `msg`, `lease` for `lease` and `event` for `event`.
  The `channel` pattern refuses the repository names `.` and `..`.
- **Why**: `docs/protocol.md` says that a reader ignores an unknown field and
  that a new optional field keeps version 1. A closed schema refuses such a
  message. JSON Schema has no keyword for a length in bytes. A body of 8192
  bytes has at most 8192 characters, so the bound refuses no legal body.
- **Dropped**: a closed envelope (conflicts with "Versioning"); a `maxLength`
  that claims to be the limit; a tighter `file:` key pattern now (issue #7
  owns the lease keys).
