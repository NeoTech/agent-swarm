# Optional branch and PR links on leases and queue entries

Status: decided (owner-approved design: additive and reversible). Issue:
NeoTech/agent-swarm#188, found in #156. The gap row is in `docs/dataflow.md`, table "Expected
and implemented now".

## Problem

A lease covers an issue and files. Nothing linked the lease to the branch,
the pull request, the review slot and the merge entry of the work. When an
agent stopped, the next agent did not find these from the broker.

## Chosen

- **Two optional fields on an issue lease.** `branch` and `pr` are fields of
  the take (`POST .../leases`). Only an `issue:` lease has `branch`. `pr`
  stays necessary on the review lock and is its identity. On an issue lease
  `pr` is a link. A `file:` or `coordinator:main` lease has neither. (Since
  NeoTech/agent-swarm#425 a `file:` lease can have `pr`; see
  `425-file-lease-pr.md`.)
- **Validation at the edge.** `branch` uses the existing branch rule of a
  queue `base` (`isBranch`: 1 to 200 characters of `A-Z a-z 0-9 . _ / -`,
  first a letter or a digit, no `..`, no `//`). `pr` is a whole number from
  1 to 10 digits, as on the queue. The broker also checks the branch for a
  token text and for the admin secret, as it does for keys and modules. The
  CLI has the same branch rule (`lease_args::parse_branch`) and refuses a
  bad value as a usage error (exit code 2) before any request.
- **The holder changes the link with a take.** A take by the holder with a
  new `branch` or `pr` renews the lease and changes the link. The broker
  answers `200` with the same `lease_id` and writes one `lease` message
  (`op: "take"`, body `<holder> linked issue:<N> to ...`). The link is thus
  in the log as well as in the lease table. A take with neither field keeps
  the link, as an empty module list keeps the modules. This keeps an old
  client that renews with a plain take correct.
- **`coor lease renew <N> --branch/--pr`.** The heartbeat route takes only
  `{}`, and an older broker refuses other bodies. Thus the CLI sends the
  heartbeat, finds the held lease of the key and its kind, then sends a take
  with that key, kind and the link. Both calls are safe to send again.
- **Queue entries.** `enqueue` takes an optional `branch` (`coor queue
  <kind> enqueue --branch <name>`). The entry stores it. `pr` is already a
  field of each entry. The queue events also carry `branch` when it is set.
- **The chain is a view.** The lease list answer already held the queue
  snapshot. Each lease with a link now also has `review_slot` and
  `merge_entry`: the first queue entry of that kind with the same `pr`, or,
  for a lease with a branch and no `pr`, with the same `branch`; else
  `null`. The broker computes this at each list (`worker/src/lease_links.ts`)
  and stores nothing new. A lease with no link gets no new field.
- **Storage.** The lease table gets the column `branch TEXT` (null). A table
  of an older broker gets it with `ALTER TABLE ... ADD COLUMN` at start
  (`worker/src/lease_row.ts`, after a `PRAGMA table_info` check). The
  existing `pr` column holds the link of an issue lease. The backup writes
  `branch` only when it is set, and restores a snapshot with or without it.

## Compatibility

- Nothing becomes necessary. An old client sends neither field and gets the
  same answers and messages as before. A lease with no link has no new
  field in the lease object, in the `lease` message or in the backup.
- A new client with an old broker gets `400` when it uses `--branch` or the
  `pr` of an issue lease. Without the new options it works as before.
- Reversible: a broker of the old version reads the new table (the extra
  column is ignored), and it does not read the links.

## Dropped

- **A separate link record or route** (for example `POST .../links`). It
  would need its own permissions, expiry and backup. The lease already has
  one holder, an expiry and a log message, so the link rides on it.
- **Storing the review slot and merge entry on the lease.** They have their
  own life in the queue. A copy would go stale. The join at list time is
  always current.
- **A heartbeat body with the link.** An older broker refuses a heartbeat
  body that is not `{}`, so the CLI would fail on it with no clear reason.
- **A call to clear a link.** No use was found. The release ends the lease
  and its link. It can be added later as an additive field.
- **The web console lease line.** PR #201 changes the fleet view now. The
  console shows nothing new in this change. A follow-up can add the branch
  and the PR to the lease line from the same list data.
