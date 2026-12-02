# 224: restore of a snapshot from a source clock that is ahead

Status is proposed - waits for the maintainer.

## Problem

Restore checked the upper time bounds of a snapshot against
`ref = min(exported_ms, now)`. The bounds are `taken_ms` and `expires_ms`
of a lease, and `enqueued_at`, `reserved_until`, `taken_at` and
`expires_at` of a queue entry. If the source broker clock was ahead of the
target clock, a snapshot with lease or queue activity inside the clock
skew failed with `invalid channel backup`. It restored only after the
target clock caught up.

## Chosen

- The upper time bounds use the export time `exported_ms`. The source
  broker clock wrote each row time and the export time, so the bounds
  compare times of one clock.
- The 5-minute limit stays: the export time can be at most 5 minutes
  after the target time.
- The liveness test stays at `ref`: a live legacy `review` lease together
  with a live review reservation or active review lease is refused at
  `min(exported_ms, now)`. Both holds fall with time, so the check at
  `ref` also covers `now` and each later time.
- Restored rows keep their source times, as before.

## Effect

A restored lease or queue lease can live at most 5 minutes longer by the
target clock than by the source clock. A crafted snapshot with a future
export time also gets at most 5 minutes past the normal window. It has one
holder, so there is no
double lease (Prime Directive). The source broker is stopped before the
restore (`docs/runbook.md`).

## Dropped

- Keep `ref` for the bounds (fail closed until the clocks agree). This
  makes an immediate restore fail after an outage for no safety gain.
- Shift each restored time by the skew. This changes the snapshot data and
  gives a different export after restore. The skew is not known exactly.
- Clamp each expiry to `now` + the window. This also changes the data, and
  it changes the review hard limit relation.

## Tests

`worker/test/backup_skew.test.mjs` restores a snapshot from a source clock
3 minutes ahead, and checks each upper bound at the export time.
`worker/test/backup_invariants.test.mjs` keeps the review-hold checks at
`now`.
