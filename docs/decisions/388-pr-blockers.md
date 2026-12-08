# 388: what blocks a PR in the console

## Chosen

- Three REST calls for each PR, in the reader thread that already reads the
  issue: `pulls/N` (draft, mergeable, head sha), the check runs of the head and
  the reviews (100 for each page, at most 5 pages, because the newest are last).
- One pause for all calls. A pause on the PR calls drops the issue answer too,
  so that both are read again after the pause.
- A change request counts until its author approves or the review is dismissed.
  A comment does not end it. `reviewed @ old head` is the newest review on an
  older head when no change request stands on the head. This is the GitHub rule
  for one reviewer; the issue text did not say it.
- `mergeable` null is not a conflict. Checks: only check runs (GitHub Actions).
- The PR detail is in the agent detail under each PR lease. No new key.
- The reader now also reads the PR of review and fixup leases, of `pr` fields
  and of active queue slots, so that the Doing line can show their state.

## Dropped

- `N open threads`. The resolved flag of a review thread is only in GraphQL,
  which needs a credential. The console reads without one. Giving it a token
  is a decision for the maintainer (see the comment on #388).
- Legacy commit statuses (not check runs).
- A new detail key: the agent detail already opens with Enter.
