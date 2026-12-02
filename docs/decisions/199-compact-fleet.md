# 199: Compact Fleet view for a dashboard

- **Status**: proposed
- **Chosen**:
  - The default fleet order is the Live leases order, descending. Agents
    with live leases come first. Inside each group, the agent with the
    newest Last seen comes first. A click on the Live leases header
    reverses this order. The other column sorts do not change.
  - The Version column stays in the table, but its cell is empty for a
    current, dev, unknown or newer version. Only the update mark of an
    outdated client shows. The column has no width until one row shows the
    mark (CSS `:has`).
  - The fleet table shows short ages ("now", "5m", "4h", "3d"). The long
    form is the `aria-label` of the time, and the ISO time is its tooltip.
    A lease age under one hour shows minutes only ("40m").
  - A lease line shows the key (never cut, it wraps when it is too long),
    the GitHub title (cut with an ellipsis), the label chips, the lease
    kind and the age.
  - On a phone, each agent is one card: the name, owner, role and last
    seen on the first line, then one line for each lease, with the title
    under the key. An empty lease or version cell takes no space.
  - `?dashboard=1` hides the filters, the help, the owner chips, the Send
    and Admin help sections, and the width limit of the page. It does not
    load or save the saved view, so a hidden filter cannot hide agents.
- **Why**: issue #199 asks for a dashboard that shows what the agents do
  now, on a monitor and on a phone.
- **Dropped**:
  - A new sort key "active" with its own header button. The Live leases
    sort already orders by leases; a second control adds no value.
  - Removal of the Version column. The update mark must stay visible, and
    the tests and the phone labels use the column.
  - A dashboard toggle button. A URL parameter is enough for a screen that
    stays open, and it needs no stored state.
