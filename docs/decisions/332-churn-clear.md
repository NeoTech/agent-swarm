# 332: Clear one item of the Churning box

- **Status**: proposed
- **Chosen**:
  - **Store.** A new table `churn_clears` (key, broker time, the release
    time of the last counted cycle of the item, actor) in the channel
    object. A new clear of a key replaces the old one. The broker
    deletes a clear after 24 hours (the longest churn window: an older
    clear hides no counted cycle) and keeps at most 2000 clears. A restore
    does not copy them, as for the cycle records of #264.
  - **Rule.** The churn rule of #264 does not change. After it, the broker
    removes each item whose last counted release is at or before the last
    counted release that the clear hid. The broker does not compare with the
    time of the clear: the clock of a Durable Object does not move inside
    one request, so a release can have the same millisecond as the clear
    (review finding). So the item shows again as soon as one new short hold of the
    key is released after the clear and the key still churns ("a new short
    cycle after the clear shows it again"). The count of the item then
    includes the cycles before the clear, so a person sees the whole loop.
  - **Dropped alternative for the rule**: count only the cycles after the
    clear. Then the item comes back only after `churn_cycles` new short
    holds. The issue asks for the item to show again on a new short cycle.
  - **Who can clear.** A new action `churn_clear`: an `admin` token, the
    `console` role (a GitHub console session) and a full web login. Each
    other agent role and a read-only web login get 403. The channel object
    checks the role again (`canClearChurn`). A `channel-admin` cannot clear:
    it manages tokens, not the work of agents.
  - **Who can list.** `GET .../churn` has the `read` action: each role
    that reads the channel. The items have the free-text release reasons,
    so the `bridge` role, which reads only the lease list, cannot read them
    (review finding). The items are the data of the console snapshot.
  - **Answer of a key that is not in the box.** `200` with
    `cleared: false`, and nothing is stored. A double click, a stale page
    and a script that runs twice get a clean answer. A 404 would also break
    the route walk of the console session test (#121), which calls each
    route with a live session.
  - **Actor.** The broker keeps the agent name of the caller
    (`web-console-<user>` for a web login), never a token id. The audit
    entry `churn_clear` has the full actor and the key.
  - **Console.** The web console has a "Clear" button on each item of a full
    login. After the broker accepts the clear, the page removes the item at
    once and writes a status line. The page keeps the hidden release time
    of each key that it cleared, so a snapshot that was already on its way
    does not show the item again for one poll. A refused clear keeps the item and shows
    the HTTP status. `coor console` (terminal) gets no new key: it shows the
    change at its next snapshot (5 seconds). `coor churn clear` is the CLI
    form for a person in a terminal.
  - **Feature name.** `churn` in the broker feature list (#276).
- **Why**: issue #332. A stale item stayed in the box for more than one hour
  after its cause was gone, and hid the items that need action.
- **Dropped** (the optional item 3 of the issue):
  - An automatic clear when the issue or the PR closes. The broker does not
    read GitHub for leases; Camcraft stays the record. A later issue can add
    it in the bridge.
  - A clear on a long hold. The rule of #264 already ends the churn on a
    hold of `churn_short_min` or more.
  - A "cleared by `<actor>` at `<time>`" line in the box. The audit history and
    the answer of the clear have this data. A short-lived line needs a new
    snapshot field and a display timer in both consoles for little value.
