# 264: Churning leases and the release reason

- **Status**: proposed
- **Chosen**:
  - **Release reason.** The release route already took `?reason=` for a
    forced release and ignored it on a release by the holder. The broker
    now keeps it for the holder too. The lease object of the `release`
    event has `reason`, and the body ends with the reason in
    parentheses, as for a bridge release. `coor lease release --reason` already sent the query;
    only its help text changes. An old client sends no reason and gets the
    old answer. The schema of the lease object gets an optional `reason`.
    A restore accepts `reason` only on a release event.
  - **Cycle record.** The lease desk writes one row to a new table
    `lease_cycles` (key, holder, take time, release time, reason) in the
    transaction of each release. It deletes rows older than 24 hours (the
    longest window) and keeps at most 2000 rows. A forced release also
    records a cycle with its reason. An expiry records no cycle: the agent
    did not drop the lease.
  - **Churn rule.** A key churns when it has `churn_cycles` or more holds
    shorter than `churn_short_min` minutes, released in the last
    `churn_window_min` minutes, after its last long hold. A live hold that
    is already long also ends the churn. So a fourth hold of 10 minutes
    ends the churn while it is held, and stays the boundary after its
    release. When no short hold is released for the window, the count goes
    under the limit and the churn ends. One agent or several agents count
    the same.
  - **Settings.** The three numbers are optional fields of the admin queue
    `rules` operation (`coor queue review rules --churn-cycles 3
    --churn-window-min 120 --churn-short-min 5 --reason ...`). The
    operation is admin-only and audited (`queue_rules`), and the state
    stores a field only when an admin sets it, so the state of an
    unchanged channel stays as before (#242). Ranges: cycles 2 to 32,
    window 10 to 1440 minutes, short hold 1 to 240 minutes.
  - **Read.** The broker computes the churn list at each console snapshot
    from the rows, the live leases and the rules, and sends it as `churn`.
    The churn state changes no lease and refuses no take.
  - **Console.** A `churn` badge in the label chips of the lease line, in
    the Leases list and on the Fleet row of the holder. A "Churning" box
    above the Fleet table, hidden when the list is empty. Recent messages
    show the reason of a release event after the key.
  - **Expiry and forced release (review of #270, findings 3 and 4)**:
    kept as above. An expiry records no cycle: the issue asks for leases
    that agents take and release, and an agent that crashes in each
    session already shows as idle or gone in the live state. A forced
    release records a cycle of the old holder with the reason of the
    coordinator: a coordinator that takes a lease away again and again
    after a short hold is the same loop. A clean-up of a stale lease
    usually ends a long hold, and a long hold ends the churn, so the
    clean-up does not show as churn.
  - **Terminal console (scope addition of 2026-12-03)**: `coor console`
    shows the same data from the same `churn` list
    (`cli/src/console/churn.rs`): a red `churn` badge after the lease line
    in the fleet and in the Leases view, a red "Churning" box at the top of
    the fleet column (hidden when no lease churns; at most 8 rows), and the
    release reason after the key in the message list. Each text goes
    through the control-character filter of the console.
- **Why**: issue #264. The user found a take and release loop only in the
  raw lease feed, and could not see why the agents dropped the lease.
- **Dropped**:
  - A new admin route and CLI command for the three numbers. The queue
    `rules` operation already has the admin permission, the audit event,
    the reason and the CLI parser. A separate route adds about twenty files
    for the same rule.
  - Churn from the message log. The log keeps lease events, but a scan of
    the log at each console snapshot costs more than a small table, and the
    log can lose old events to its retention.
  - A copy of the cycle rows in a backup. The rows are a short history for
    a hint in the console, not a record. A restored channel starts with no
    churn.
  - The change to the `coor` skill of consumer repositories (ask agents to
    give a reason). It is outside this repository, as the issue says.
