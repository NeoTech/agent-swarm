# Merge queue order by dependency with `--after`

Status: decided (owner-approved design: additive and reversible). Issue:
NeoTech/agent-swarm#186, found in #156. The gap row is in `docs/dataflow.md`,
table "Expected and implemented now".

## Problem

The merge queue served the first entry of a base first. A stacked PR could
be first in line before the PR below it. The order came from a tool of the
project. The broker did not know it.

## Chosen

- **The agent gives the order.** A merge `enqueue` takes an optional `after`:
  1 to 16 different PR numbers. The CLI option `--after <PR>` is repeatable
  and takes a comma list. The broker stores the list on the entry. Only a
  merge enqueue takes it; a review entry and other operations refuse it.
- **A dependency blocks while it is in the queue.** `merge next` skips an
  entry when a PR of its `after` list has a merge entry in the queue
  (waiting or active, on any base). It serves the first eligible entry. When
  each permitted entry of the base waits, the answer is 409 `queue_wait`
  (CLI exit 5), not `merge_hold`.
- **A dependency that is not in the queue is satisfied.** The broker sees
  only its queue. A PR that merged, was cancelled or was never queued does
  not block. So no entry waits forever. A dependency that enters the queue
  later blocks the entry again until it leaves the queue.
- **A hold does not lock a fix** (review of PR #210). While the merge hold
  is on, a dependency that the hold stops (no `fix-hold`) does not block a
  `fix-hold` entry. Else the fix waits forever behind an entry that cannot
  merge during the hold. A `fix-hold` dependency still blocks. Without a
  hold the order does not change.
- **A dependency that left unmerged is reported.** A `cancel` or an expiry
  of a dependency adds its PR to `left_unmerged` on the waiting entries. It
  is in the `next` answer and the event body. The agent confirms on GitHub
  that each `after` PR merged before it merges the child. A `release` adds
  no note. When that PR is queued again, merged and released, the release
  removes it from `left_unmerged` (NeoTech/agent-swarm#211).
- **A waiting entry does not expire.** A dependency on a different base
  blocks the child until it leaves its own queue.
- **`waits_for` is visible.** The `list` answer and the console queue data
  add `waits_for` (the PRs of `after` that are still queued, except a
  dependency that a merge hold stops and a `fix-hold` entry skips) to each
  entry that has `after`. The event body has `left_unmerged`. The terminal console shows `waits for #N`. The broker
  computes it on each read and does not store it.
- **Cycles are refused.** An entry that names its own PR, or whose `after`
  lists lead back to its PR through the queued merge entries, gets 400
  `bad_dependency`. No entry is added. A cycle can only close at an enqueue,
  because `after` does not change after the enqueue.
- **No change without `after`.** Old stored entries have no `after` and get
  no `waits_for`. The one merge lease of each base, the hold and the
  `fix-hold` priority work as before. A repeated enqueue returns the stored
  entry and keeps its `after`.

## Why

- The design is additive: an old client sends no `after` and sees the same
  answers. The field can be removed again with no state migration.
- The broker does not read GitHub (decision 96). The agent that knows the
  stack gives the order. The `branch` link of #188 stays a view; the order
  does not depend on it.
- "Not in the queue is satisfied" is the one rule that cannot block the
  queue for ever. `waits_for` lets a coordinator see a blocked entry and act.

## Dropped

- **Block on a dependency that was never queued.** An entry could wait for
  ever, and the broker cannot tell a merged PR from a forgotten one.
- **Read the stack from GitHub** (the base branch of each PR). The broker
  does not call GitHub (decision 96).
- **Order by the `branch` link of #188.** A branch name does not say which PR
  is below it.
- **An admin `reorder` operation.** More state and a new permission; `after`
  covers stacked PRs.
