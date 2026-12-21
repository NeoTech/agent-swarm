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
- **Skip `file:pr/<N>` in `LeaseTable.next`.** `next` treats a candidate `N`
  as leased when `file:pr/<N>` is held by another holder, so `coor next` does
  not select an issue whose `take` would be refused.
- **Partial PR (`Refs #556`).** `cli/src/digest_help.rs` (`claimed_by_other`)
  is on open PR #540 and not on `main` yet, so this PR leaves it for after
  #540 merges.

## Dropped

- **Checking only one direction for `pr` links (`file:pr/<N>` rejecting `pr: <N>`,
  while allowing a lease with `pr: <N>` while `file:pr/<N>` is live).**
  That asymmetric rule allowed a second holder to acquire or renew `issue:<M>`
  with `pr: <N>` while another holder already held `file:pr/<N>`. Checking
  `file:pr/<pr>` on both acquisition and renewal keeps the exclusion symmetric.
