# 585: `coor wrap` sends a line as a bracketed paste

Status: proposed (decided by the worker of #585). The maintainer can change
each item.

## Problem

`coor wrap` wrote a line to the tool as fast keys. Claude Code 2.1.354 to
2.1.356 turns a long line into a paste mark, but it leaves old text on the
screen behind the mark. The check before Enter then reads a text that is not
the typed line, so no Enter goes. That is correct, but the text stays in the
field and holds each later line. The measurements are in #585: with a
bracketed paste, the field shows only the mark.

## Decision

1. **A bracketed paste when two conditions are true.** The tool has mode 2004
   on (`ESC [ ? 2004 h`), and the profile has `bracketed_paste = true`. Then
   coor writes `ESC [ 200 ~`, the line and `ESC [ 201 ~` in one write, under
   the lock of the writer. No key of the user can go between them. coor knows
   the mode from the output of the tool. It reads the mode under that lock,
   immediately before the write.
   Else coor writes the line as keys, as before.
2. **Each line, not only a long line.** The length at which Claude Code
   changes a text to a mark is not documented. One way for all lines needs no
   such number.
3. **Each control character becomes a space, two times.** `classify::clean`
   does it for the text of a message, as before. `paste::bytes` does it again
   for each line at the write, for a paste and for keys. The control
   characters are C0, DEL and C1. The end of a paste and Enter each need one
   of them. The function looks at one character at a time, so a sequence that
   is cut in two or nested cannot become whole again. The deliverer uses the
   same text for its compare.
4. **The checks do not change.** The rules before the line, the compare of the
   field text with the typed line, the key check and the separate Enter stay
   as they are. A text behind the mark still stops the Enter.
5. **`bracketed_paste` is `false` for a profile of the file.** It is `true`
   for the built-in `claude` profile only. A different tool can show a paste
   as a mark that its profile does not know, and then no line would get its
   Enter. An existing profile thus keeps its behaviour.
6. **A resize keeps the mode.** coor makes a new screen model for a new size.
   A second, small parser reads the same output only for the mode, and no
   resize changes it. Thus a mode change that comes in two reads, with a resize
   between them, is not lost. A window that is too small for the screen model,
   and a failure of that model, do not lose the mode. The clear that coor
   makes after a resize goes only to the screen model (#587).
7. **Nothing goes while a paste of the user is open.** The input classifier
   looks for the start and the end of a paste in the bytes of the user, also
   when a read cuts a mark. Between them, coor sends no line, no key and no
   Enter, and the log gets one line. The key thread sets the state before the
   start goes to the tool, and clears it after the end is written. coor reads
   the state under the lock of the writer, immediately before the line and
   before Enter. A line that this check stops goes back to its place in the
   queue. After the end, the rules for a field with text of the user apply.

## Dropped

- **Accept text behind the mark.** It can be text of the user (#451, #453).
- **Remove the text from the field after a failed check.** coor cannot know
  that the text is its own.
- **A paste with no look at mode 2004.** A tool with the mode off reads the
  start of the paste as keys.
- **A copy of the mode to the new screen model.** It lost a mode change that
  was not complete at the resize. coor then sent a paste to a tool that had
  turned the mode off (review of PR #586).
- **The mode from the moment of the field check.** The tool can turn the mode
  off after that check. coor then sent a paste to a tool that had turned the
  mode off (second review of PR #586).
- **Only the 3 seconds with no key as the guard of a paste of the user.** A
  paste can stop for longer before its end. The paste of coor then closed it,
  and coor sent Enter (third review of PR #586).
- **A time limit for an open paste, or an end that coor sends.** coor cannot
  know that the user has finished. The hold has no limit.
- **`true` as the default for each profile.** See item 5.

## Known limits

- After a failure of the small parser, coor does not know the mode. It types
  nothing until a resize, and then keys until the tool sets the mode again.
- A resize can still cut a different sequence for the screen model, as before
  #585. Its last part can then show as text until the tool draws again.
- coor can only know a mode change that it has read. If the tool turns the
  mode off and coor has not yet read that output at the write, the line still
  goes as a paste.
- If the end of a paste of the user never comes, coor sends nothing more in
  that session. The log line tells the reason.
- A start mark of a paste of the user that stops after `ESC` or `ESC [` does
  not hold the lines: these are also the Escape key and Alt+`[`. A stop after
  `ESC [ 2` holds (#587).
- A paste that starts and ends between the check of the field and the write
  does not hold the line, as for a key at that time. The line then goes behind
  the text of the user and gets no Enter.

## Tests

- `paste_tests.rs`: `ESC [ 201 ~` whole, cut in two, nested and as C1; CR, LF
  and other control characters; 5000 random hostile lines.
- `pty_paste_tests.rs`: a fake tool in a pseudo-terminal keeps each byte. A
  long line gets its Enter and does not hold the next line. Hostile text
  gives no key. A tool without mode 2004, and a profile without the key, get
  keys, and the text behind the mark still stops the Enter. A mode that
  changes between the check of the field and the write counts at the write.
- `pty_open_paste_tests.rs`: a paste of the user with 900 characters and a
  pause of 4.5 seconds before its end, with a direct message that waits. The
  same paste starts immediately before the write of the line, and immediately
  before Enter.
- `pty_keys_tests.rs`: a paste is open before its start goes to the tool and
  until its end is written. `input_tests.rs`: the marks, cut at each byte.
- `write_tests.rs`: coor reads the mode while it holds the writer lock. An
  open paste stops the line and the Enter.
- `model_tests.rs`: the mode goes on and off, and a resize keeps it,
  also at each point in the middle of a mode change, also with a resize that
  cuts a dialog (#587).
- Not run by the worker: `scripts/wrap-live-test.sh` with Claude Code.
