# 459: only a key of the user stops the Enter of `coor wrap`

Status: proposed (decided by the worker of #459). The maintainer can change
each item.

## Problem

`coor wrap` 0.1.14 typed a nudge or a direct message into the input field,
but sent no Enter. The log said `the user pressed a key after the text was
typed`, but the user pressed no key. The input thread counted each read from
the terminal of the user as a key. A terminal also sends reports and
answers: focus reports, mouse reports and answers to the queries of the
tool.

Live check (tmux 3.7b, `focus-events on`, `mouse on`, Claude Code 2.1.346,
a private tmux server with a client attached through `script`): with
0.1.14, a window switch in the time between the typed text and Enter gave
the focus report `ESC [ O`, and the line got no Enter. The new build with
`COOR_WRAP_TRACE=1` logged these kinds: a DCS answer, device attributes and
a mode report at the start of Claude Code, focus reports at each window
switch, and mouse reports (`ESC [ < 35 ... M`, a move with no button) when
the mouse pointer moved over an active window. A detached session gets no
focus and no mouse reports, so the earlier live tests passed.

## Chosen

1. **A streaming classifier** (`cli/src/wrap/input.rs`). It reads each read
   from the terminal and says if it had a key of the user. It keeps its
   state from one read to the next, so a split sequence is read as one.
   Each byte still goes to the tool unchanged and in order. Only a read with
   a key sets the time of the last key. The lock order of #446 item 11 does
   not change.
2. **Keys**: text, control keys, a lone Escape, Alt keys, CSI and SS3 key
   sequences, CSI-u key events and a bracketed paste. **Not keys**: focus
   reports, mouse reports, cursor position reports, device attributes, mode
   reports, keyboard flags, window and status reports, each CSI answer with
   a private marker, and DCS, OSC, APC, PM and SOS strings. The list is in
   [docs/wrap.md](../wrap.md#what-counts-as-a-key).
3. **When unsure, a key.** A false key only stops one Enter (the old
   behaviour). A false "not a key" can send Enter after a real key of the
   user. Thus an unknown CSI final byte, a broken sequence, a read that ends
   after `ESC` or after a string start, and `ESC [ 1 ; 2..16 R` (a modified
   F3, the same form as a cursor report at row 1) count as keys. A string
   stops at a control byte or after 4096 bytes. Text that comes in the same
   read directly after a string start (`ESC P`, `ESC ]`) is part of the
   string and does not count: this is a known limit (see `docs/wrap.md`).
   Claude Code drops that text too, so it does not get an Enter. (Changed
   by #453: text after a string start counts when no answer starts with
   its first byte, and a read that ends after `ESC [` or `ESC O` counts at
   once. See [453-wrap-enter-check.md](453-wrap-enter-check.md).)
4. **Mouse reports never count.** A click, a move or the wheel does not
   change the text of the input field of the supported tool. A mouse paste
   arrives as text or as a bracketed paste, and that counts.
5. **Diagnostics.** The no-Enter line names the kind of the key (for
   example `(input: text)`), never its text. `COOR_WRAP_TRACE=1` logs one
   `coor wrap: input: <kind> (<shape>)` line for each kind of escape
   sequence, at most one for each kind in a second. The shape has no text
   of the user.

## Dropped

- **Ignore all input that starts with ESC.** Arrows and Escape are keys of
  the user, and Escape can clear the field.
- **Turn off focus and mouse reporting.** coor would have to change the
  modes that the tool sets. The tool needs them.
- **Count only printable text.** An arrow or Backspace after the typed text
  changes the field. Enter must not go then.
- **A time limit for an open sequence.** The input thread blocks in the
  read and has no clock. The rules of item 3 give the safe side without
  one.

## Tests

`cli/src/wrap/input_tests.rs` (each report and key form, whole and split at
each byte; UTF-8 over two reads; ESC alone and `ESC [`; a long OSC answer
in three reads; a paste; broken sequences; the trace gate).
`cli/src/wrap/pty_input_tests.rs` (end to end: focus, cursor and mouse
reports after the typed text do not stop Enter; a real key still stops it
and the log names `text`).
