# 491: `coor wrap` waits a settle time before a typed line counts as lost

Status: proposed (decided by the worker of #491). The maintainer can change
each item.

## Problem

The rule of #476 (item 4 of `476-wrap-late-enter.md`): 60 seconds after the
typed text, the owed Enter ends and the line counts as lost when the field
reads empty and the tool wrote output after the text.

A tool that was stopped for more than 60 seconds (`kill -STOP` in the live
test, a stall of the host in the field) draws the empty field first when it
continues, and shows the typed text only after that. The first output makes
both conditions true. `coor wrap` logged `the line counts as lost`, then the
text showed, no Enter went, and the text in the field held each later line.
`scripts/wrap-live-test.sh` case `stop-70s-second-line` failed 2 times in 3
on `main` `9456ec7` with Claude Code 2.1.346. Version 0.1.16 has the defect.

## Decision

1. **A settle time after the bound.** A new timing `Timings::owed_settle`,
   5 seconds. After the bound (`Timings::owed`, 60 seconds), the line counts
   as lost only when the field reads empty and the time from the start of
   the settle time is `owed_settle` or more. The start of the settle time is
   the latest of three times:
   - the bound: the typed time plus 60 seconds;
   - the first output of the tool after the typed text;
   - the start of the current run of empty reads of the field. A field that
     shows text (also a start of the line) or is absent (a dialog) starts
     the settle time again when it reads empty again.

   The first output after the text is the time of the last output that the
   loop of `coor wrap` sees at its first tick with output after the text. It
   is late by one tick (50 ms) at most.
2. **The cases of the clock.**
   - The tool wrote nothing since the text (a stopped tool): no settle time.
     The Enter stays owed with no limit, and the log has the line
     `the Enter of the typed line stays owed ...` once, as before.
   - The first output comes after the bound (a stopped tool continues at 70
     seconds): the settle time starts at that output. If the typed line
     shows in 5 seconds, the late Enter goes. This is the defect of the
     issue.
   - Output came only before the bound (the tool drew once after the text,
     then stayed idle, and the text was dropped): the settle time starts at
     the bound. The line counts as lost at 65 seconds. The wait is not
     endless, and the output before the bound does not end it at once.
   - The tool writes all the time (a spinner, and the text was dropped): the
     first output came before the bound. The line counts as lost at 65
     seconds.
   - The field is absent (a dialog) or shows text at the end of the settle
     time: the line is not lost yet. The settle time starts again at the
     next empty read.
3. **The Enter of a lost line.** A line that counts as lost after the settle
   time stays known to the deliverer. When the field later shows that line
   alone (the compare of #453 gives `Line`, also the paste mark), the user
   pressed no key after the text was typed, and coor typed nothing since,
   coor sends Enter. The log line is the line of each late Enter:
   `coor wrap: late Enter for the typed line after <n> s`. The key check
   under the writer lock (`write::enter`) uses the time of the lost line:
   the loop keeps that time after the `Lost` step.

   A key of the user, or a new typed line of coor, ends this. When coor
   typed the next line on top and the field shows both lines, the compare
   gives `Other`: no Enter for either line. The next line then gets the log
   line `coor wrap: no Enter for the typed line: the input field showed a
   text that is not the typed line`.
4. **The log line of a lost line** tells the settle time:
   `coor wrap: no late Enter for the typed line: the input field showed no
   text in 60 s and for 5 s after output of the tool: the line counts as
   lost`.

## Dropped

- **A longer bound only.** A stop or a stall has no upper limit, and the
  first output after a stall still comes before the text.
- **A settle time from the first output after the bound only.** A tool that
  wrote only before the bound and then stayed idle would keep the Enter
  owed with no limit, and each later line would wait.
- **A check that the tool wrote during the settle time.** The same problem:
  an idle tool with a dropped text writes nothing.
- **Recovery after a line on top.** Two lines in one field cannot get one
  Enter: the tool would get both lines as one message.

## Known limit

A stall that starts after output of the tool after the text, and lasts past
the bound and the settle time, still makes the line count as lost while the
tool is stopped. The next waiting line is then typed on top. If no line
waits, the lost line gets its Enter when it shows (item 3).

## Tests

- `deliver_settle_tests.rs`: output after the bound and then the text 2
  seconds later gives a late Enter; an empty field for the settle time
  after output loses the line and the next line goes; a dialog in the
  settle time starts it again; output only before the bound counts from the
  bound; a lost line that shows alone gets its Enter; a key or a line on
  top gives no Enter.
- `pty_stall_tests.rs`: a fake tool in a pseudo-terminal stops for 2
  seconds (the bound of the test is 1 second), draws the empty field, and
  shows the typed text 0.5 seconds later (late Enter in the settle time) or
  2.5 seconds later (lost, then the Enter of the lost line). Both failed
  before the fix with `the line counts as lost` and no Enter.
- Live: `scripts/wrap-live-test.sh --case stop-70s-second-line`.
