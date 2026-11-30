# Queue metrics

Status: proposed - waits for the maintainer.

## Choice

Read the queue gauges from `WorkflowDesk`. Keep lease gauges in `Metrics`.
Use the channel queue rule for the review limit. Count live reservations
and active reviews as used slots. Do not count the old review lease.

Queue depth counts waiting and reserved entries. It excludes active
leases. An expired reservation counts as waiting. An expired active
lease does not count. Read the state without writes or new events.

Store `enqueued_at` from the broker clock on each new entry. Keep this
time when a reservation expires. Report the age of the oldest pending
entry in milliseconds. Use `null` when the queue is empty or a pending
entry has no enqueue time. Use zero after a clock rollback.

Report the manual hold with its reason and source `manual`. When no hold
is set, report `hold: false`, `reason: null`, and `source: null`.

## Reason

The queue owns its limits, reservations, leases, and hold. One read from
this state avoids a second set of counters that can differ from it.
Older entries have no recorded enqueue time. A new time would give an
incorrect age. Queue depth includes reservations because those entries
still wait for a lease take.

## Dropped

- Keep the fixed review limit and the old review lease count. These values
  do not describe the queue.
- Count active leases as queue depth. They no longer wait in the queue.
- Add an enqueue time to old entries at deployment. This gives a false age.
- Run a queue operation during a metrics read. This can add events and
  change reservations.
