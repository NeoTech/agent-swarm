# 263: Doing column in the web console Fleet table

- **Status**: proposed
- **Chosen**:
  - The web console page computes the Doing value. The `/console`
    snapshot already sends the leases and the queue entries (`queue`),
    and the page already has a GitHub reader for lease titles and labels.
    No broker route, protocol field or agent command changes.
  - `review`: an active review entry of the queue (state `active`, not
    expired on the broker clock), the old review lock (`review` key), or an
    `issue:N` lease of kind `review`.
  - `merge`: an active merge entry of the queue.
  - `fixup`: an `issue:N` lease of kind `fixup` (the agent said so), or a
    work lease whose open PR has `needs-rework` or `conflicts`. The PR is
    the `pr` field of the lease. The GitHub reader reads it as
    `/repos/<repo>/issues/<pr>` and keeps its `state`. A lease without a
    `pr` uses the labels of issue N, because the broker does not know the
    PR of the issue and the page does not search GitHub.
  - `issue`: an `issue:N` work lease with a closed PR or with neither
    label.
  - `issue?`: the GitHub reader has no data for the issue or PR: not
    loaded yet, an HTTP error, or a rate limit pause.
  - `idle`: no value above. `file:` and `coordinator:` leases do not count.
  - Each value links to its PR (`pull`) or issue. The values show in a
    fixed order: review, fixup, issue, issue?, merge, idle.
  - The Doing chips (`all` and each value) are in the filter area, are
    saved with the view, and show in the one-line filter summary of #262.
    The `issue` chip also shows `issue?` rows.
  - The column is between Last seen and Live leases. On a phone it takes
    its own line in the fleet card.
- **Why**: issue #263 asks for one word for each agent, from data that
  the broker and the GitHub reader already have. A computation in the page
  needs no broker change and no new GitHub call from the broker, which does
  not read GitHub (docs/protocol.md, section 20).
- **Dropped**:
  - A Doing field computed by the broker. The broker does not read GitHub
    labels, so it cannot give `fixup` or `issue`.
  - A GitHub search for the open PR of an issue without a `pr` field. It
    costs one more request for each issue under a tight anonymous rate
    limit.
  - The column in `coor console` (the terminal console). It has no GitHub
    reader. A later issue can add it.
