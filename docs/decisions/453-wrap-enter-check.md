# 453: `coor wrap` sends Enter only when the field shows the typed line

Status: proposed (decided by the worker of #453). The maintainer can change
each item.

## Problem

From the review of PR #447 (#446) and of the fix of #459:

1. `cli/src/wrap/deliver.rs` sent Enter when the input field had any text.
   `docs/wrap.md` and `docs/decisions/446-coor-wrap.md` (item 6) say that
   the field must show the typed text. Text that the tool puts into the
   field, or a menu with `❯` at the left edge between two `─` lines, could
   get the Enter.
2. The Enter race fix in `cli/src/wrap/pty.rs` (the writer is locked before
   the time of the last key is read) had no test of its own.
3. `cli/src/wrap/pty.rs` ignored a failed write of the typed text, but the
   log said `typed:`.
4. Text in the same read directly after a string start (`ESC P`, `ESC ]`)
   was read as a part of the string, up to 4096 bytes, and did not count as
   a key.
5. A read that ended in `ESC [` or `ESC O` recorded no key until the next
   byte.

## Chosen

1. **Compare the text.** `screen::field_text` reads the cells of the field
   rows that have visible text (not the prompt, not a dim hint) and removes
   the white space. (Later #451 replaced it with `screen::read`, which also
   gives dim text: see `451-wrap-dim-field-text.md`.) The deliverer keeps the typed line in the same form and
   sends Enter only when the two are equal. White space is not compared,
   because a long line wraps and a tool can indent the next rows. At the
   give-up time the log says `the input field showed a text that is not the
   typed line` when the field has a different text.
2. **The write step is a module of its own** (`cli/src/wrap/write.rs`).
   `write::enter` locks the writer, then reads the last key, and writes
   Enter only when no key came after the typed text. Its tests pin the rule,
   the lock order, and that a key that waits for the writer goes after Enter.
3. **A failed write is logged.** `write::type_step` logs
   `coor wrap: typed: <line>` only after a good write. A failed write logs a
   `coor wrap:` line that says so, and the deliverer drops the typed state
   (`Deliverer::write_failed`): no Enter. The line is not typed again,
   because a part of it can be in the field. The line stays in the monitor
   log, and the end line of `coor wrap` counts it with the lines that got no
   Enter. A failed write of Enter is logged too.
4. **A string start with a first byte that no answer has is an Alt key.**
   The first bytes of the answer forms in `cli/src/wrap/input_tests.rs`
   are: OSC a digit (its number, for example `OSC 11 ;`), DCS a digit
   (DECRQSS `DCS 1 $ r`) or `>` (XTVERSION `DCS > |`), APC `G`. No PM or SOS
   answer is known, and no answer is empty (`ESC` or `BEL` at once). Each
   other first byte makes the introducer an Alt key, and the byte is read
   again from the ground (it is a key of its own).
5. **`ESC [` or `ESC O` at the end of a read is an Alt key**, and the next
   read starts from the ground, as for `ESC` alone and a string introducer.
   A CSI state that waits would hide the digits of the next keys.

## Dropped

- **Compare with the white space.** A wrapped line, an indent of the next
  rows or a no-break space after the prompt would then stop each long line.
- **A prefix match** (the field starts with the typed line). Text of the
  tool after the line (for example a completion) would then get the Enter.
- **Type the line again after a failed write.** A part of the line can be
  in the field, and the user then gets the line two times.
- **Wait for the second byte of a string answer.** The rule of #459 item 3
  is "when unsure, a key", and a known first byte is enough to keep each
  recorded answer. A longer form list would need forms that no test holds.

## Risks

- A tool that shows a long typed line in a short form (for example a mark
  for a paste) gets no Enter. The line stays in the field and the log says
  so. Claude Code with a line of 2000 characters was not checked live.
  Changed by #476: Claude Code shows a line of 1240 characters as
  `[Pasted text #1]`, and such a line got no Enter. The profile key
  `paste_mark` now makes the mark count as the typed line
  ([decision 476](476-wrap-late-enter.md)).
- Alt+Shift+P and then a digit or `>`, Alt+`]` and then a digit, or
  Alt+`_` and then `G`, in one read, is still read as an answer.

## Tests

`cli/src/wrap/deliver_tests.rs` (a different text: no Enter and the reason;
a wrapped line gets its Enter; a failed write gives no Enter),
`cli/src/wrap/screen_tests.rs` (the field text of Claude Code screens, a
menu in the field), `cli/src/wrap/write_tests.rs` (a key after the text: no
Enter at the write step; the lock order; a failed write of the line and of
Enter; the Type step of the loop forgets a line that failed),
`cli/src/wrap/pty_other_text_tests.rs` (end to end: a fake tool that
shows a different text gets no Enter), `cli/src/wrap/input_tests.rs` (text
after each string start is a key; known answers are no key; `ESC [` and
`ESC O` at the end of a read are an Alt key).
