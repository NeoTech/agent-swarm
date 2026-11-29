# 1: wire protocol version 1

Issue: #1. Research: NeoTech/agent-swarm#11, comments "Research 2/7" to
"Research 5/7". The protocol is in `docs/protocol.md`.

## Transport (decision of #2)

- **Status**: proposed.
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

- **Status**: proposed.
- **Chosen**: an optional client `nonce` on each send. The broker stores
  nothing for a second send with the same (`from`, `nonce`) pair, and
  answers with the first `seq`.
- **Why**: the Prime Directive forbids a duplicated message. Without a key, a
  client that loses the answer must choose between a lost message and a
  duplicate.
- **Dropped**: no retry key (duplicates on retry); a hash of the body as the
  key (two equal messages are legal).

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
- **Why**: the Prime Directive puts "no lost message" first. A cursor written
  before the print can lose a line in a crash.
- **Dropped**: cursor before print (can lose a message).
