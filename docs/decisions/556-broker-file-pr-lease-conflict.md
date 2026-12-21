# Mutual exclusion between `file:pr/<N>` and `issue:<N>` or `pr: <N>`

Status: partial (broker side; `cli/src/digest_help.rs` waits for PR #540). Issue: NeoTech/agent-swarm#556.

## Problem

`coor digest --help-wanted --take` leases `file:pr/<N>`. Previously the broker
checked only the primary key `leases.key`, so one agent could take `file:pr/<N>`
while another held `issue:<N>` or a lease linked to `pr: <N>`, and the reverse.

## Chosen

- **Check in `LeaseTable.take` inside `transactionSync`.** After `expire(now)`
  and the exact-key check, `take` looks up any live lease of another holder
  (`holder <> request.holder`) that conflicts:
  - Taking `file:pr/<N>` (1 to 10 digits without leading zero) checks
    `key = 'issue:<N>' OR pr = <N>` (`ORDER BY key LIMIT 1`).
  - Taking `issue:<N>` checks `key = 'file:pr/<N>'`.
  If found, `take` increments `lease.refused` and returns `status: "held"` with
  the conflicting `LeaseRow`, which `LeaseDesk.take` maps to `409 lease_held`.
  Because `LeaseDesk.take` and `LeaseTable.take` run inside one
  `storage.transactionSync` with no `await`, the check and write are atomic.
- **Skip `file:pr/<N>` in `LeaseTable.next`.** `next` treats a candidate `N`
  as leased when `file:pr/<N>` is held by another holder, so `coor next` does
  not select an issue whose `take` would be refused.
- **Partial PR (`Refs #556`).** `cli/src/digest_help.rs` (`claimed_by_other`)
  is on open PR #540 and not on `main` yet, so this PR leaves it for after
  #540 merges.

## Dropped

- **Refusing `file:pr/<N>` against `issue:<M>` when `M` differs and only
  `request.pr` matches `file:pr/<N>`.** Kept strictly to the `file:pr/<N>` <->
  `issue:<N>` / `pr: <N>` pair specified in #556, so other `file:` leases or
  links are not blocked unexpectedly.
