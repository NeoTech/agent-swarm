# Profile card as a fixed panel

Status: proposed - waits for the maintainer.

## Choice

Open the agent profile card only on a click or Enter on a fleet row.
Remove the hover (`mouseenter` under `(hover: hover)`) and the focus
triggers. Show the card as a fixed panel at the top right of the window,
with its own scroll and the Close button first. Keep `keepScroll()` for
the poll redraws.

## Reason

A wheel scroll over the fleet table moved the mouse over each row in
turn. Each row opened its own card above the table, and each card had a
different height (for example 1508 px and 1331 px). The page height
above the table changed during the scroll. Chromium anchoring then
moved the page by -176 px and -510 px, which the operator saw as a
jump. A fixed panel is out of the page flow, so a card adds no height
above the table.

## Dropped

- A card inline under the clicked row: it still changes the height of
  the table and moves the rows below it.
- `overflow-anchor: none`: no double correction was measured in
  Chromium. Native anchoring and `keepScroll()` did not add up.
- Hover with a delay: it still opens cards during a slow scroll.
