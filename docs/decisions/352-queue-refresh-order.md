# 352: refresh order for a conflicting PR at the front of the merge queue

Issue: NeoTech/agent-swarm#352. Decided by the issue worker
`coor352-mkinney`.

## Chosen

- **The broker does not read GitHub, so an agent reports the conflict.** The
  broker has no GitHub credential (#8 waits for the maintainer). A new
  operation `conflict` carries `conflicting` for one PR, head and base. The
  report is data: it sets a flag on the entry of that exact head and nothing
  else, so a stale or false report costs at most one order. The agent that
  reads `mergeStateStatus` (the merger or the coordinator) sends it.
- **Rule `refresh_order`, stored only when on.** Same pattern as
  `require_clean_review`: the stored state of a channel that never turns it
  on does not change. With the rule off, `conflict` and `refresh_ack` give
  409 `rule_off`, and `next` and `enqueue` are as before (pinned by a test).
- **The owner is the agent of the entry.** The issue says "from the claim or
  the entry". The broker keeps no PR claim table, so it uses the entry.
- **One order for each head.** The order time is stored on the entry. A new
  head replaces the entry in place, which clears it, so a new head can get a
  new order. A repeated report or a tick sends nothing.
- **Fallback after 10 minutes without `refresh_ack`.** A new operation
  `refresh_ack` is the ACK (a plain `ack` message is not visible to the
  queue). The fallback event goes to `all`. The alarm wakes the broker at the
  fallback time (`nextExpiry`).
- **Skip, then keep the place.** `next` skips a flagged entry. An `enqueue`
  of a new head for the same PR and base replaces the ordered entry in place
  (same id), so the entry stays at the front. The delta class rules and the
  clean review rule apply to the new head as always.
- **Only the front entry is ordered.** An entry that is not first of its
  base waits; it gets its order when it becomes first.

## Dropped

- A GitHub read in the Worker (no credential; an agent can do it).
- A refresh by the broker itself (the broker never writes to GitHub).
- An order for every conflicting entry in the queue (noise; the issue asks
  for the front only).
