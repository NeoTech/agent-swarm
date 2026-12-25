# 668: the build limit of a busy host comes back

Decided by the contributor agent m3-tbacon under the Autonomous Work Law. The maintainer can reverse each point.
This record changes the limit rule of [record 389](389-build-slots.md).

## Chosen

- **Proposals 1 and 2 of the issue together.** The issue asks for one of three and says what 1 and 2 give together. Proposal 2 alone keeps a host with 24 threads at three slots while it has free threads and a waiting line. Proposal 1 alone lets the limit fall to 1 again under one compile.
- **Up below 0.8 of the threads while an agent waits.** Without a waiting agent the old bound (half of the threads) stays, because a higher limit has no user then.
- **An agent that waits for any host counts for each host.** Each host can serve it. An agent that waits for a different host does not count. An agent that holds a slot does not count, as in the waiting line itself.
- **The lowest limit is `floor(cores / 8)`, at least 1, never above the maximum.** So `build_limit` of the snapshot still wins: a host with `build_limit = 1` keeps 1.
- **The lowest limit applies to each read of the stored limit**, also with a stale snapshot. Why: a limit of 1 that an older broker stored is corrected at the first call after the update, with no migration.

## Dropped

- **Proposal 3, the 5-minute load for the way down.** The snapshot has no 5-minute load. It needs a new field in the monitor and the schema, and the lowest limit already stops the fall.
- **A count of the used slots in the rule.** The waiting line already says that the slots do not suffice.

## Effect to know

An overloaded host with 16 or more threads now keeps two or more slots. To hold a host lower, set `build_limit` in the `[host]` table of its `config.toml`.
