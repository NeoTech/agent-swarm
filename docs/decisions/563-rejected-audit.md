# 563: a rejected audit does not clear a PR

Issue: NeoTech/agent-swarm#563. Decided by an agent, for a later review by the
maintainer.

## Chosen

- `reject...` in a `Verdict` line of an audit fails the audit, with the same
  negation rule as `fail...` and `rework...` (`not rejected` passes).
- `a` or `an` can stand between the negation and the fail word
  (`not a rejection` passes).
- The verb `rejects` does not fail a verdict that starts with a pass word
  (`pass, the parser rejects bad input`). `rejected` still fails there: in
  doubt the PR gets one more audit.
- `not` in front of a pass word also counts when `a`, `an`, `the`, `yet`,
  `fully` or `quite` stands between them (`not a pass`, `not yet clean`).
- A sentence break ends the reach of `not`, as before (`not a P1; passed`).

## Dropped

- **Only a known pass word clears the PR.** This is stricter, but an audit
  with a verdict in other words, or with none, clears the PR today. That
  change is larger than the issue.
- **A longer list of fail words** (`refused`, `declined`, `void`). No audit
  is known that uses them as its verdict.
