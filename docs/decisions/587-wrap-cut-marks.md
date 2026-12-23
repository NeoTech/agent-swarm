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

## Why

- Item 1 is the smallest change. The clear is for the screen model only: it
  is no output of the tool.
- Item 2: a hold that starts after `ESC [ 2` ends at the next key of the
  user. No usual key is `ESC [ 2` alone in one read.

## Dropped

- **A hold from `ESC` or `ESC [`.** A lone Escape and Alt+`[` give these
  bytes. The hold would then last until the next key, and Escape is a usual
  key for Claude Code.
- **Only a known limit for item 2.** The fix is small and has a test.

## Known limits

- A start mark that stops after `ESC` or `ESC [` for more than the quiet time
  of coor does not hold the lines. A terminal usually writes the mark in one
  write.
