# 587: Cut marks at a resize and in a paste of the user

Issue #587. Found in the review of PR #586.

## Chosen

1. **The clear of a resize goes only to the screen model.** After a resize
   that cuts a dialog, coor writes `ESC [ 2 J` into the new screen model.
   Before, this text also went to the parser of the paste mode, and it broke a
   mode change that a read had cut. Now the mode parser reads only the output
   of the tool.
2. **A start mark that stops after `ESC [ 2` holds.** `Input::paste_open` is
   true when the paste is open, and also when the bytes of the user end
   after `ESC [ 2` of a start mark. The tool already has that part, so a line
   of coor would go between the two parts. The next byte of the user decides:
   the rest of the mark opens the paste, other bytes clear the hold.
3. **Enter waits for the rest of a cut start mark.** A report of the
   terminal can have the same first bytes (a cursor position
   `ESC [ 20 ; 5 R`). It is no key, so it must not stop Enter.
   `Input::paste_mark` (and `Keys::paste_mark`) tells this hold from an open
   paste. The wrapper loop holds also a typed line while a mark is cut. If a
   mark comes after that check, `write::enter` sees it under the writer lock
   and gives `Enter::Held`: nothing goes, and the deliverer goes back to its
   state before the step. After the rest, the loop reads the field and the
   keys again and decides again. A report lets Enter go only if the field
   still shows the typed line alone. The rest of a paste start stops Enter,
   as before.

## Why

- Item 1 is the smallest change. The clear is for the screen model only: it
  is no output of the tool.
- Item 2: a hold that starts after `ESC [ 2` ends at the next key of the
  user. No usual key is `ESC [ 2` alone in one read.
- Item 3: the tool can draw its field again while a mark is cut. An Enter
  that uses the old check could then submit a text that coor did not write.
  Thus the loop does the full step again after the hold.

## Dropped

- **A hold from `ESC` or `ESC [`.** A lone Escape and Alt+`[` give these
  bytes. The hold would then last until the next key, and Escape is a usual
  key for Claude Code.
- **A short wait for the rest in `write::enter`.** The check of the field is
  old after the wait (found in the review of PR #609).
- **Only a known limit for item 2.** The fix is small and has a test.

## Known limits

- A start mark that stops after `ESC` or `ESC [` for more than the quiet time
  of coor does not hold the lines. A terminal usually writes the mark in one
  write.
- A cut start mark whose rest never comes holds the lines and the Enter of
  coor until the next key of the user. There is no time limit.
