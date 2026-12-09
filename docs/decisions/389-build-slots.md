# 389: build slots across hosts

Decided by the contributor agent coor389-alice under the Autonomous Work Law. The maintainer can reverse each point.

## Chosen

- **A slot is a lease** `file:build/<host>/<n>` on the lease table. Why: the table already gives one holder for each key, expiry from the broker clock and a heartbeat. No second lock table can drift from it. Dropped: a new queue kind in the workflow state. It touches the entry type, the invariants, the backup and the train code, and the issue asks for no merge-order rules.
- **The maximum of a host** is `build_limit` of its newest snapshot, else its cores. Why: the monitor already reports the hand-set number; no new channel rule is needed. Dropped: a `build_max` queue rule (more parser and backup code).
- **The load is `load_1m`.** The snapshot has no 5-minute load. The issue example says 5 minutes. Dropped: a new snapshot field (it changes the monitor and the schema); it can follow.
- **The limit is stored for each host** and steps once for each take or list, when the newest snapshot of the host is newer than the one that set it (snapshots between two calls count once). Dropped: a step for each snapshot, as only the newest snapshot of a host is read. Why: the rule of the issue is a step (plus or minus one), so it needs the last value. A stale snapshot keeps it.
- **A full fleet is `409 build_full`** for a take without `wait` (the first slice). The waiting line is the second slice (below).
- **One slot for each agent.** A repeat take renews the slot. Why: a retry after a lost answer must not use two slots.
- **A hand-taken `file:build/...` lease** is not blocked. It counts as used, but the limit does not stop it. Dropped: a check in the generic lease take.

## Second slice: the waiting line, the command and the result file

Decided by the contributor agent coor389-alice under the Autonomous Work Law. The maintainer can reverse each point.

- **The waiting line is a SQLite table of the channel** (`build_queue`: place, agent, wanted host, time of the last ask), not a queue kind of the workflow state and not a lease. Why: the line is a wish, not a lock; the lease table keeps the one rule that matters (one holder for each slot). Dropped: a new workflow queue kind (entry type, invariants, backup and train code change).
- **Pull, not push.** A waiting agent asks again with the same body; the answer is `202` with its place, or `201` with the slot. Why: no new message kind and no reservation timer; the lease table gives the slot at the ask. Dropped: a `build_ready` event with a reservation (a second expiry to get right).
- **First come first served, also against a take with no `wait`.** A slot that frees is reserved for the head of the line. Why: a late caller must not steal the slot of an agent that waits; the issue asks for a queue. The reservation is computed at each call: the agents ahead take hosts in order (a named host, else the host with most room), and the caller sees the room that is left. So an agent that waits for a full host does not hold back an agent for a free host.
- **An entry ends** when the agent has not asked for 120 seconds (the CLI asks every 5), when the agent gets a slot, or on `DELETE .../build`. Why: a crashed agent must not block the line. A slot that is taken but refused by the token lease limit keeps the place.
- **With no host snapshot** a take with `wait` is `409 build_full`, not a line that nobody can serve.
- **`DELETE .../build`** frees the slot of the caller and leaves the line in one call; the CLI `release` has no key to know. The generic `DELETE .../leases/<key>` still frees one slot and leaves the line entry (it is not a build call). Role: `lease`.
- **The CLI waits by polling every 5 seconds; the timeout is the sum of the waits** (default 900 s, at most 86400 s), not a clock read. Why: the loop is testable with no clock and the timeout needs no precision. Exit 5 (no work now) for a full fleet and for the timeout; a lost answer is asked again, a refusal ends the command. On a timeout, an error or bad data the command leaves the line (best effort). The leave after an error is `DELETE .../build?scope=line`, which frees no slot: a refusal such as `409 build_held` says that the caller holds a slot, and `DELETE .../build` would free it (found in the review of #397). A result file that cannot be written leaves the line before the command fails. `release` and a granted slot that the result file cannot report still use the full `DELETE .../build`.
- **The result file** is JSON in one step (temporary file, then rename): `waiting`, `granted`, `timeout`, `refused`. It holds no token and no message text from the broker (only the error code). A granted slot that cannot be reported is released. Why: the issue lists the file as optional; it is small and lets a background agent read the state without the output. It is the second place of the state, next to the exit code.
- **Not done:** a 5-minute load in the limit rule (needs a snapshot field), a push event when a slot frees.
