# A calm web console: Fleet first, one card for each machine

Status: decided. Issue: NeoTech/agent-swarm#438.

## Problem

The Hosts section filled the first screen, and Fleet was far below it. A
machine with six agents had six host entries with the same values and 18
charts. The filters used three rows. Many fields showed no value (`usage -`,
`runner none`).

## Cause of the repeated machine

The broker already groups the agents by host label. But the label was random
and was kept in the settings folder, and each agent must have its own settings
folder (README.md, and `docs/briefing-workers.md`). Thus each agent of one machine sent its own label. A change
of only the page cannot find out which labels are one machine.

## Chosen

- **The label comes from the machine ID.** The label is `h-` and the first 4
  bytes of the HMAC-SHA256 of the machine ID with a fixed key. `[host] label`
  still wins. Without a machine ID, the random label stays. The schema, the
  broker and the stored snapshots do not change.
- **One card for each machine.** The machine values come from the newest
  snapshot of the group. The usage and the capacity belong to an agent, so they
  are in the open card.
- **Empty fields do not show.** Sizes are in GB or TB, with factors of 1000:
  the snapshot counts a disk in units of 10^6 bytes.
- **Fleet is the first section.** The "Churning" box moves into the Fleet
  section. It stays above the table, because a person must act on it.
- **Filters are closed on each screen size.** Role, Doing and Owner are `select`
  elements. A chip on the Filters line shows each active filter and removes it.
  Retired and Gone stay off by default, as before.
- **One theme button.** It changes between light and dark. Without a saved
  choice, the system theme applies. A small script before the style reads the
  saved choice, so the first paint has the correct theme. Reset view goes back
  to the system theme.
- **Docs is the README.** The repository has no GitHub Pages site.
- **The first snapshot does not anchor the scroll.** With the shorter top, the
  empty Send form is in the upper half of a 1440 x 900 window before the first
  snapshot. The scroll anchor of #296 kept it in place, so the new Fleet rows
  pushed Fleet above the screen. The first snapshot of a channel now uses only
  a focused Send or reply field as an anchor. Later snapshots use all the
  anchors of #149 and #296.

## Dropped

- **Group the cards in the page** by equal values. Two machines can have the
  same values, and the values of one machine change between two snapshots.
- **A shared label file** outside the settings folder. It needs a new location
  and write permission on each system, and an agent in a sandbox cannot use it.
- **A third theme state (Auto) on the button.** The issue asks for one button
  with two states.
- **No anchor at all at scroll position 0.** A user at the top who types in
  the Send form of a short page needs the anchor of #296.

## Limits

- An agent with an older `coor` keeps its random label and its own card until
  its machine has the new version and its monitor starts again.
- The old label and the new label of one machine are not joined. The page shows
  the newest snapshot of each agent, so the old card goes away with the first
  new snapshot.
- Machines that are copies with the same machine ID share one card. Set
  `[host] label` on them.
- The label has 32 bits. Two machines of one channel have the same label with a
  probability of about 1 in 4 x 10^9 for each pair.
- A person who knows a machine ID can calculate its label. The label gives no
  access.
- The terminal console does not change.
- **Build slots follow the label.** `coor queue build` groups its hosts by the
  same label (`worker/src/build_limit.ts`). All agents of one machine now
  share one build limit, so a machine gives fewer slots than before. A slot
  that an agent took under its old label does not count against the new label
  until that lease ends. A script with `--host <old label>` gets
  `404 unknown_host` after the old snapshots expire.
- **The build limit is the one of the newest snapshot.** The broker and the
  card use `build_limit` of the newest snapshot of the machine; the broker
  uses the core count without it. Set the same `[host] build_limit` in each
  settings folder of one machine.

## Tests

The optional browser test in `worker/test/web_console_bar.test.mjs` checks that
the bar is one line and that Fleet shows without a scroll at 1440 x 900. The
normal suite and CI skip it. Run it in `worker/` with an installed Playwright:

```sh
COOR_PLAYWRIGHT_PATH=/path/to/playwright/index.mjs \
COOR_SCREENSHOT_DIR=/path/to/folder \
node --test test/web_console_bar.test.mjs
```

It writes screenshots of invented data to `COOR_SCREENSHOT_DIR`.
`docs/images/console-default-light.png` is one of them. The browser test in
`worker/test/web_console_top.test.mjs` checks the first Fleet row at 1440 x 900
after the first snapshot. The unit test "the first snapshot of a page keeps the
top of the page" in `worker/test/web_console_send_scroll.test.mjs` runs in CI.
