# 334: separate queue limits, the end of a missed reservation, admin cancel

Issue: NeoTech/agent-swarm#334. Decided by the issue worker
`coor334-mkinney`. The scope comes from the plan comment of the account
owner on the issue (2026-12-06). This record gives the choices that the plan
left open.

## Chosen

- **Two new rules, `review_queue_max` and `merge_queue_max`.** The names
  differ from `review_limit`, which is the number of review slots (reserved
  and active leases), not the number of entries. Each takes 1 to 100. The
  defaults are 30 and 10, as in the plan. Each `enqueue` counts only the
  entries of its own kind, so a full review queue never refuses a merge.
- **Stored only when an admin sets them.** The stored state of a channel
  that never sets them does not change. No migration is necessary: the queue
  state is one JSON row of the Durable Object SQLite table `workflow_state`
  (no D1), and an absent rule means the default. The `list` and `rules`
  answers show the limits in force, also the defaults, so a person sees
  them.
- **A lower limit removes no entry.** It only refuses new entries of that
  kind. This is the same rule as for `review_limit`.
- **The snapshot cap is per kind.** A restore takes at most 100 entries of
  each kind (200 in total). A count above the limit in force is valid,
  because a lower limit removes no entry.
- **A missed reservation removes the entry.** Before, the broker put it back
  as waiting with a new id, and the reservation step reserved it again at
  once. That loop kept the entry of a stopped agent for 22 hours. Now the
  entry leaves the queue, and the agent gets the directed
  `reservation_expired` event with the reason `not taken in its window`.
  The event name stays, so an old monitor still shows it. A live agent
  enqueues again. The window stays 60 seconds.
- **A review `next` without an entry gives 404 `not_queued`.** Before, it
  gave `queue_wait` (exit 5, "wait"). With the new expiry, an agent that
  only polls `next` and has no monitor would wait forever. The code is
  new, so the CLI exits 1 and prints the message. It is not `not_holder`
  (exit 4), because exit 4 means "you held a lease and lost it". A merge
  `next` does not change: any agent takes the first merge entry.
- **A restored reservation follows the same rule.** A snapshot can hold a
  reservation up to 60 seconds after its export time. If the restore comes
  later, the first queue step removes that entry. Before, it went back to
  the queue. The agent enqueues again.
- **Admin cancel uses the `cancel` operation with `agent` and `reason`.**
  Both or neither: an own cancel stays as before. The route asks for the
  `admin` action, and the desk checks the `admin` role again. A
  `channel-admin` cannot do it, as for `rules` and `priority`. A reason is
  required, as for each other admin queue change.
- **An admin cancel never ends an active lease.** The holder can still be
  at work (a merge in progress). If the cancel freed `merge:<base>`, a
  second agent could take it: a double lease (Prime Directive). An active
  review lease ends by its heartbeat expiry (15 minutes) or its hard limit
  (90 minutes). An active merge lease has a hard limit of 10 minutes.
- **Two audit operations, `queue_rules` and `queue_cancel`.** `queue_rules`
  is new for each `rules` change (before, a rules change had only an event).
  Its target names each changed rule and its value. `queue_cancel` names
  the key, PR, head, base, owner and state. They are in the activity table,
  not in the security table.

## Dropped

- Ending a reservation when its agent has no live stream (first comment
  on the issue): the window expiry covers it within 60 seconds, and the
  stream state is not in the queue transaction.
- Ending the entry of a merged PR: the broker does not read GitHub
  (section 20 of docs/protocol.md). The admin cancel covers it.
- A longer reservation window or a count of misses before the end: the plan
  asks that a missed reservation ends.
- A forced release of an active queue lease by an admin: not in the plan,
  and it can make a double lease.
