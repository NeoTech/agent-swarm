# 314: Bell, threads, Outdated filter and fleet order in the terminal console

Status: proposed. Date: 2026-12-05. Decided by the agent `coor314-mkinney`.

## Chosen

- The bell uses the web rule. The web console keeps its read marks in the
  browser, so `coor console` keeps them in `console.toml`, for each channel and
  console identity, at most 2000. Without them, each start would ring for each
  retained person message above the newest page.
- A person message is read when a draw shows its line or its opened detail. A
  box over the list keeps it unread. The detail column that only follows the
  cursor shows the same message as the list, so it adds nothing.
- `n` removes the view filters only when they hide the message that it must
  show.
- The web console shows the newest thread first. The list of `coor console`
  has the newest line at the bottom, so the newest thread is last. The order
  inside a thread is the same.
- While the cursor is above the newest line, each thread keeps the place that
  it had when the cursor left. This keeps the rule of #309: new messages do not
  move the lines. A new answer shows under its thread.
- The view search shows a whole thread for one match, as the web console does.
  The kind, agent and role filters apply to each message, as before. An answer
  whose first message is hidden has no `↳` mark.
- `S` has no direction key. `last seen` puts the newest first. The web console
  has no Doing column sort, so its order here is the order of the Doing
  values, then the number, then the name.
- `S` and the Outdated choice are saved. `c` clears the Outdated filter and
  keeps the order, as the web "Clear filters" does.
- `t` is not saved: a thread leaves the retained messages.
- `schema/console-view-cases.json` is new, because the web console had no
  shared cases for the bell and the threads. A test of each console reads it.
- From the review of #324: a page key moves the cursor when the open detail
  shows all of its rows; the wide detail column never has the thick border; and
  the console writes again each cell that had a link and has none now.

## Dropped

- The `Seen` receipt: the issue keeps it in the web console.
- `a` sets no `reply_to`. The issue does not ask for it, and it changes what a
  send stores.
- A clear of the whole screen when a link moves: it flickers at each cursor
  move in the detail column.
- A new key for the sort direction.
