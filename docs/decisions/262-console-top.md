# 262: Tight top section of the web console

- **Status**: proposed
- **Chosen**:
  - The "Role help" box above the Fleet heading is removed. A "?" button
    next to the "Fleet role" label opens the same lines in a fixed panel
    over the page. The panel does not move the Fleet table. Close and
    Escape close it. The role chips and the role cells keep their own
    role tips.
  - The Admin help section of a full login has a "Roles" part with the
    same role lines, so the role help is also reachable from Admin help.
  - The filter area keeps the native `details` element. Its "Filters"
    summary line is now visible on each screen width. When the area is
    closed, the line shows the active filters, for example
    `role: all · owner: alice · services hidden`.
  - The browser saves the open or closed choice in the localStorage key
    `coor.console.filters` (`open` or `closed`). Only a click on the
    "Filters" line saves it. The `/` key opens the area for a search and
    saves nothing. Without a saved choice, the area is open on a wide
    screen and closed on a phone, as before. Reset view removes the key.
  - The owner chips of a full login move from the Fleet section into the
    filter area, so that no filter row stays between the Fleet heading and
    the table.
  - The "? Admin help" link in the page header is removed. The Admin help
    link in the section links stays.
  - On a screen wider than 700 px, the page uses less vertical space:
    smaller page heading, smaller paddings and margins, and a smaller row
    gap in the Fleet table. The 44 px touch targets stay.
- **Why**: issue #262. The user looks at the Fleet table most of the time,
  and a click aimed at the Fleet heading opened the Role help box. On a
  1440 x 900 window with the filters closed, the first Fleet row is now
  visible without a scroll (pinned by a Playwright test).
- **Dropped**:
  - A native `popover` attribute for the role help. A plain `hidden`
    panel works in each browser that the console supports and in the test
    DOM.
  - Smaller buttons and chips on a wide screen. The phone layout test
    requires 44 px targets on a touch screen at 1024 px, and the saved
    space is small when the filters are closed.
