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
- Call budget (review of #390): 60 unauthenticated calls an hour. The state of
  one PR is read at most one time in 30 minutes (cache 40 minutes) and never for
  a closed PR. One open PR costs about 12 to 14 calls an hour: about four PRs
  fit. A failed state call counts as a read, and an old head state can stay for up
  to 40 minutes. The detail shows the 20 newest reviews.

## Dropped

- `N open threads`. The resolved flag of a review thread is only in GraphQL,
  which needs a credential. The console reads without one. Giving it a token
  is a decision for the maintainer (see <https://github.com/NeoTech/agent-swarm/issues/388#issuecomment-7522641777>).
- Legacy commit statuses (not check runs).
- The state of a closed or merged PR, and the PR numbers that an agent status
  names (only leases, queue slots and `pr` fields are read).
- A new detail key: the agent detail already opens with Enter.
