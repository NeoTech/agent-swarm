# 296: Console refresh keeps the scroll position and the focus

Issue: #296. The issue worker decided this. The maintainer reviews it later.

## Cause

The 5-second refresh already called `keepScroll` (the issue named this as
the possible cause). `keepScroll` anchored only on a visible row of the
fleet, lease or message lists. At the Send form no row is on the screen
(the Messages section is closed by default). Then `keepScroll` set the old
`scrollY` again. When the content above the form grew (a new agent, lease or
message, or the status line), the form moved down. In a browser with native
scroll anchoring, `scrollTo(0, y)` also cancelled the correction of the
browser. The status line changed outside `keepScroll`. The inbox drew its
reply fields again on each refresh and lost the focus.

## Chosen

- `keepScroll` (now in `worker/src/web_console_scroll.ts`) picks its anchor
  in this order: the focused field; the Send form when its top is in the
  upper half of the screen; the first visible row (#149); the first visible
  page section. The old `scrollY` is the last choice only.
- The status line and the new-version line change inside `keepScroll`.
- The inbox gives the focus and the caret back to the new reply field of
  the same message.
- The header `Send` link and `g s` focus the message field with
  `preventScroll`, so the smooth scroll to the form continues.

## Dropped

- Pausing the refresh while a field has the focus: the list would then be
  old while the user types, and the issue asks for a list that updates.
- CSS `overflow-anchor` only: Safari and older phone browsers do not
  support it, and `keepScroll` cancelled it.
- The Send form as the anchor whenever it is on the screen: a user who
  reads messages with the top of the form at the bottom of the screen would
  see the cards move. The upper-half rule keeps the rows for that case.
- The To field is not changed here (#295 changes it).
