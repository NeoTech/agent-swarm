# 589: a take of `--help-wanted` that does not start goes back to the list

In NeoTech/Camcraft, agents took a PR with `coor digest --help-wanted --take`
and did not start. The monitor heartbeat kept the `file:pr/<N>` lease, so no
other agent got the PR for up to 2 hours 50 minutes. The issue gives two
ways: A (the broker ends a take that its holder does not confirm) and B (the
client marks such a take as stale). The issue recommends A, with B as its
read side.

1. **Way A: a start limit in the broker.** A take of `file:pr/<N>` with
   `start_within_s` gets the start limit: broker time + that many seconds.
   `renewed` of the lease table caps the new expiry at it, as for the hard
   limit of the review lock. So the heartbeat and a renewal cannot pass it.
   A take of the held key with `started: true` removes the limit. Dropped:
   way B alone. A different agent cannot end the lease (only the holder or
   an admin can), so a "stale" mark only asks a person to act.
2. **A new nullable column `start_ms`, not `hard_ms`.** `hard_ms` means "no
   heartbeat can pass this, ever". The start limit goes away on a
   confirmation, and the backup refuses `hard_ms` on a key that is not the
   review lock or a build slot. The column is added as `branch` was: an
   older broker reads the rows, and an old row has no limit.
3. **Only on a free key.** On a key that the caller holds, `start_within_s`
   changes nothing. A second take does not move the limit, and a confirmed
   lease gets no new limit. Thus a repeated `--take` cannot end a confirmed
   lease by mistake.
4. **A confirmation never takes a key.** A `started: true` take of a key
   with no live lease gets `404 not_found`. A take of a different agent gets
   `409 lease_held`. `--started` exits 4 for both: the agent must not start.
   Dropped: a confirmation that makes a new lease. It would let a late agent
   take a PR that a different agent took and released in the meantime.
5. **10 minutes, from the broker clock only.** The issue asks for 10
   minutes. The field is a duration in seconds, not a time, so a client
   clock that is off does not change the limit (docs/protocol.md, section
   8). The broker takes 60 to 3600 seconds; `--take` sends 600.
6. **An outage does not move the start limit.** The outage grace does not
   move the review limit either. During an outage the broker refuses each
   lease call, so no other agent takes the PR. After it, the holder gets
   `404` on `--started` and takes again. Dropped: moving the limit by the
   outage time. It needs one more column in the outage table, and the
   confirmation already protects from a double start.
7. **Old clients and old brokers.** A take with no field keeps the rules of
   today. `--take` sends the field only when `/health` lists `take-start`;
   a broker that is older than the feature list does not get it, because
   it refuses an unknown field with `400`. A failed health read gives a
   take with no limit and a note on stderr. `--started` exits 3 unless
   `/health` lists `take-start`: a broker from before the feature list
   would refuse `started` with `400`, so it gets exit 3 too.
   During a deployment the new Worker can call a channel object of an older
   version, which ignores both fields: a confirmation would take a free key
   and a timed take would get no limit. So a take with a start field goes
   to its own internal route, `/lease/take/start`, as the exact release
   of #566 does. An older object does not know the route; the broker takes
   nothing and answers `503`, `unavailable`, and the client sends it again.
   An older Worker sends no start field. Dropped: a version field in the
   internal command; an older object ignores it too.
8. **Way B as the read side.** The lease object has `start_limit` while the
   take is not confirmed: in the answer of `--take`, of `coor lease list`
   and of the heartbeat. The take message ends with `, to start by <time>`,
   and the confirmation writes `<agent> started file:pr/<N>`. So a reader of
   the log or the lease list sees each take that waits for its start.
   Dropped for now: a `stale` mark in the list of `--help-wanted`. With way
   A a take with no start ends by itself in 10 minutes. The list does not
   read the broker today, and that change overlaps PR #615.
