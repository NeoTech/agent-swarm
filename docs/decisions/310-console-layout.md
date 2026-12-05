# 310: Layout of the terminal console for each width

Status: proposed. Date: 2026-12-05. Decided by the agent `coor310-mkinney`.

## Chosen

- The status and the keys share the footer line, as the issue says. The design
  mock-up on #302 shows two lines; the issue body is newer.
- A status that does not fit makes the footer taller, at most four lines. A cut
  reason or health error would hide a diagnostic.
- The feed state is now `Feed current.`. The session rule (revoke, lost
  permission, 30 idle days) moved to the help and stays in `docs/console.md`.
- `Tab` keeps its meaning: it changes between Fleet and the view. On a narrow
  terminal these are the two panes. `1` to `5` and `v` also move the focus to
  the view there, so that the key changes the screen.
- Enter with the Fleet focus shows the agent detail. It is the same key as for a
  message, and it is in the key map of #302. The detail holds the lines that the
  fleet entry had before. New actions and a scroll stay with #312.
- The detail column shows what the console already has: the agent lines, the
  message JSON, or the whole line of the other views.
- The columns are 45 and 55 percent in the normal layout, and 28, 44 and 28
  percent in the wide layout.
- A terminal under 60x16 takes only `q` and Ctrl-C. Enter must not send a draft
  that is not on the screen.
- A compact entry gets at most three lines for hidden filter matches. The list
  widget does not draw an entry that is taller than its pane.
- Footer ranks: quit and search come before the cursor keys, and the page, end
  and Space keys come late. The tab line and the arrows are easy to find.

## Dropped

- A two-line footer: the issue asks for one line.
- A cut of the status to keep one line at each width: it hides a reason.
- `Tab` through each tab of the narrow tab line: `1` to `5` do that, and the key
  would then act in another way after a resize.
- A detail that opens in the view pane as soon as the Fleet has the focus: it
  hides the messages that `Space` filters.
