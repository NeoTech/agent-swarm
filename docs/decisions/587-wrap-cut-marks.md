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
   mark comes after that check, `write::enter` frees the writer and reads the
   keys again, for at most `MARK_WAIT` (0.5 s). A report then lets Enter go;
   the rest of a paste start stops Enter, as before.

## Why

- Item 1 is the smallest change. The clear is for the screen model only: it
  is no output of the tool.
- Item 2: a hold that starts after `ESC [ 2` ends at the next key of the
  user. No usual key is `ESC [ 2` alone in one read.
- Item 3: a terminal writes a report in one write, so its rest comes in the
  next read at once. The wait is short and has a limit: the wrapper loop does
  not stop for a mark that never ends.

## Dropped

- **A hold from `ESC` or `ESC [`.** A lone Escape and Alt+`[` give these
  bytes. The hold would then last until the next key, and Escape is a usual
  key for Claude Code.
- **Only a known limit for item 2.** The fix is small and has a test.

## Known limits

- A start mark that stops after `ESC` or `ESC [` for more than the quiet time
  of coor does not hold the lines. A terminal usually writes the mark in one
  write.
- A cut start mark whose rest comes later than `MARK_WAIT` after a check of
  Enter counts as an open paste: that Enter does not go. Before the Enter
  step, the wrapper loop waits for the rest with no limit.
