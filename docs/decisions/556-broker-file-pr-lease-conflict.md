# Mutual exclusion between `file:pr/<N>` and `issue:<N>` or `pr: <N>`

Status: partial (broker side; `cli/src/digest_help.rs` waits for PR #540). Issue: NeoTech/agent-swarm#556.

## Problem

`coor digest --help-wanted --take` leases `file:pr/<N>`. Previously the broker
checked only the primary key `leases.key`, so one agent could take `file:pr/<N>`
while another held `issue:<N>` or a lease linked to `pr: <N>`, and the reverse.

## Chosen

- **Check in `LeaseTable.take` inside `transactionSync` on both acquisition and renewal.**
  After `expire(now)` and validating ownership/kind/modules on any existing lease,
  `take` computes the resulting `pr` link and checks for any live lease of another
  holder (`holder <> request.holder`) that conflicts:
  - Taking or renewing `file:pr/<N>` (1 to 10 digits without leading zero) checks
    `key = 'issue:<N>' OR pr = <N>` (`ORDER BY key LIMIT 1`).
  - Taking or renewing `issue:<N>` checks `key = 'file:pr/<N>'`.
  - Taking or renewing any lease whose resulting `pr` is `<N>` checks
    `key = 'file:pr/<N>'`.
  If found, `take` increments `lease.refused` and returns `status: "held"` with
  the conflicting `LeaseRow` without updating the existing lease, which
  `LeaseDesk.take` maps to `409 lease_held`. Because `LeaseDesk.take` and
  `LeaseTable.take` run inside one `storage.transactionSync` with no `await`,
  the check and write are atomic.
- **A bridge take leaves out a link that conflicts.** The bridge renews a
  `github:<login>` lease only by a take with the full link. A refusal of the
  whole take would end the live `issue:<M>` lease of the contributor after 15
  minutes, and a different agent could take the issue. So the take goes on
  with no `pr`. A conflict of the key itself (`issue:<N>` against
  `file:pr/<N>`) is still refused.
- **The older lease wins a stored conflict.** A broker of an older version
  could store both leases, and heartbeats would renew the two with no end.
  Now a heartbeat, or a take by the holder with the same link, renews only the
  lease with the earlier take time (at the same time: the first key). The
  other lease ends at its expiry, at most 15 minutes later. No lease is ended
  early.
- **Skip `file:pr/<N>` in `LeaseTable.next`.** `next` treats a candidate `N`
  as leased when `file:pr/<N>` is held by another holder, so `coor next` does
  not select an issue whose `take` would be refused.
- **Partial PR (`Refs #556`).** `cli/src/digest_help.rs` (`claimed_by_other`)
  is on open PR #540 and not on `main` yet, so this PR leaves it for after
  #540 merges.

## Dropped

- **Refuse the heartbeat of the two leases.** Then the two agents lose their
  leases, and a third agent can take the work of a live agent.
- **Checking only one direction for `pr` links (`file:pr/<N>` rejecting `pr: <N>`,
  while allowing a lease with `pr: <N>` while `file:pr/<N>` is live).**
  That asymmetric rule allowed a second holder to acquire or renew `issue:<M>`
  with `pr: <N>` while another holder already held `file:pr/<N>`. Checking
  `file:pr/<pr>` on both acquisition and renewal keeps the exclusion symmetric.
