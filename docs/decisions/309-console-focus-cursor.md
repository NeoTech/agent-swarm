# 309: pane focus and cursor in the console

Status: decided without the maintainer (NeoTech/agent-swarm#309).

## Chosen

- The view pane has the focus at the start. `Enter` on a message then needs no
  other key, as before.
- `1` to `5` and `v` change the view and keep the focus.
- The focus mark is a thick border and a bold title. It is a shape, so it shows
  without colour. The cursor mark is `>` in both panes.
- `Space`, `f` and the other letter keys act with either focus. Only the cursor
  keys and `Enter` follow the focus.
- The message cursor is a sequence number, or "follow" while it is on the
  newest message. `N new` counts the visible messages that arrived after the
  cursor left the newest one, and that the cursor did not reach.
- `Enter` fixes the cursor on the open message, so a new message does not
  replace it. Closing the newest message starts to follow again.
- A filter that hides the cursor message shows the cursor on the next newer
  one and keeps the sequence number.
- The cursor of the other views holds the item (lease key, queue entry, counter
  name, event number or audit line). The first line means "no item".
- Home and End go by age, as the issue says. Connections and Audit show the
  newest line first, so End is their top.

## Dropped

- Focus on Fleet at the start: `Enter` would then do nothing.
- A message cursor held as a line index: a new message would move it.
- A reversed colour bar for the cursor: a fleet entry has up to 8 lines.
- View tabs in the panel title: they are part of the layout work (#310).
