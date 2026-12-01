# Profile panel keys

Status: proposed - waits for the maintainer.

## Choice

Escape closes the profile panel when the focus is not in an input, a text
area, a select or an editable element. The existing page key handler checks
Escape before it ignores buttons, so Escape also works on the Close button.
After Escape, the focus goes to the fleet row of the agent of the panel. The
row is found by its agent ID, because a poll can draw the rows again.

A click or Enter on a row moves the focus to Close. A poll that draws the
panel again does not move the focus.

## Dropped

- A second `keydown` listener on the document. The existing handler already
  filters fields and modifier keys, and one handler keeps one rule.
- Focus back to the row after a mouse click on Close. The focus could scroll
  the page to a row far from the pointer.
