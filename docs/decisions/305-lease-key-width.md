# 305: width of a lease key in an agent row

## Cause

The page has a maximum width of 70rem. With a full login and an outdated
client, the fixed columns and the Version column leave about 100px for the
leases. The key track of the lease grid could shrink to zero and the key could
break between two letters.

## Chosen

- On a desktop (more than 700px), a lease line of the fleet is a flex line
  that can wrap. The key does not shrink and does not break. The title and the
  label chips get the room that stays.
- A key that is wider than the whole cell is cut with an ellipsis. The tooltip
  shows the full key.
- When the Version column shows, the maximum width of the page is 80rem.
  Dashboard mode (#199) keeps no width limit: the rule does not match there.
- The Leases cards and the phone layout do not change.
- This changes one rule of #199: CSS did not cut a key. Issue #305 permits the
  ellipsis with a tooltip.

## Dropped

- A larger minimum for the key track of the grid. In a narrow cell, the parts
  then go outside the cell.
- A break only at `:` and `/`. A path key then uses two or three lines.
- A narrower Version column. The update mark then uses two lines and the
  leases still do not have room.
