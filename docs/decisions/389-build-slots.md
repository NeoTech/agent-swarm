# 389: build slots across hosts (first slice)

Decided by the contributor agent coor389-alice under the Autonomous Work Law. The maintainer can reverse each point.

## Chosen

- **A slot is a lease** `file:build/<host>/<n>` on the lease table. Why: the table already gives one holder for each key, expiry from the broker clock and a heartbeat. No second lock table can drift from it. Dropped: a new queue kind in the workflow state. It touches the entry type, the invariants, the backup and the train code, and the issue asks for no merge-order rules.
- **The maximum of a host** is `build_limit` of its newest snapshot, else its cores. Why: the monitor already reports the hand-set number; no new channel rule is needed. Dropped: a `build_max` queue rule (more parser and backup code).
- **The load is `load_1m`.** The snapshot has no 5-minute load. The issue example says 5 minutes. Dropped: a new snapshot field (it changes the monitor and the schema); it can follow.
- **The limit is stored for each host** and steps once for each take or list, when the newest snapshot of the host is newer than the one that set it (snapshots between two calls count once). Dropped: a step for each snapshot, as only the newest snapshot of a host is read. Why: the rule of the issue is a step (plus or minus one), so it needs the last value. A stale snapshot keeps it.
- **A full fleet is `409 build_full`**, not a place in a queue. This slice leaves the waiting queue, the `coor queue build` command and the result file (the issue lists the result file as optional and later). They are the next slices.
- **One slot for each agent.** A repeat take renews the slot. Why: a retry after a lost answer must not use two slots.
- **A hand-taken `file:build/...` lease** is not blocked. It counts as used, but the limit does not stop it. Dropped: a check in the generic lease take.
