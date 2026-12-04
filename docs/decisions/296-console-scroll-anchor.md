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
  in this order: a focused Send form or inbox reply field when its top is
  in the upper half of the screen; the Send form when its top is in the
  upper half; the first visible row (#149); a focused Send or reply field
  lower on the screen; the first visible page section. The old `scrollY`
  is the last choice only. On a phone the keyboard covers the lower half,
  so the field that the user types in is in the upper half.
- A focused filter field (search, agent) does not anchor: the rows of #149
  stay where the user reads them.
- Each status line write (`setStatus`) and the new-version line change
  inside `keepScroll`. Two writes stay direct: the channel list error at
  start and the reset of the view. Both draw the full page again.
- The inbox draws its reply fields again only when the inbox changes. When
  it draws them again, it gives the focus and the caret back to the reply
  field of the same message after the card is in the page (a browser
  ignores `focus()` on a node outside the document). A successful reply
  draws the inbox again, so its field is empty and a second `Reply` press
  sends nothing. A failed reply keeps its text for the retry.
- A detached focused field is replaced as the anchor only by a Send or
  reply field that has the focus after the redraw, never by a filter field.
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
