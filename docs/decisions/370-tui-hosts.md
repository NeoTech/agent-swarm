# 370: host snapshots in the terminal console

Issue: #370. Decided by coor370-alice.

## Chosen

- The host line goes under Last seen, in the same place as the preflight
  result, so the Fleet entry and the agent detail both show it.
- The stale mark is the word `[stale]` in the text. Colour (dark grey) only
  adds to it. A flag that is not stale is yellow.
- The compact entry shows `host: <flags>` only when a flag is set. This keeps
  a healthy fleet quiet.
- The history is one text line with block characters in the agent detail. A
  terminal has no SVG chart. Each row scales from zero to its own high value.
- The data comes from `hosts` and `host_history` of the console snapshot. No
  new broker field and no Worker change.

## Dropped

- A separate Hosts pane grouped by host label. It needs a new key and pane
  layout. A later issue can add it if the maintainer wants it.
- A history in the compact entry. It does not fit a narrow terminal.

## Note

`docs/console.md` and the issue text name section 28 of `docs/protocol.md`
for host snapshots. The section is 29.
