# 477: `coor wrap` waits for a quiet tool only up to a limit

Status: proposed (decided by the worker of #477). The maintainer can change
each item.

## Problem

`coor wrap` (#446) typed a nudge only after 1.5 seconds with no change of
the screen. Claude Code 2.1.346 draws the timer of a background subagent
(and of a background shell with a status line) each second. This also
occurs while the session waits for the user. Thus the screen was never
quiet while a subagent ran, and the nudge waited until the subagent ended.
On 2026-12-12 two sessions got a message to their agent id at 20:03:17 and
20:14:46 (UTC). The nudge was typed between 20:40:39 and 20:42:19, 26 to 37
minutes later. A direct message does not have this delay since #464.

The issue gives the goal: a nudge reaches an idle session with a background
subagent in less than 2 minutes.

## Chosen

Option 3 of the issue: a limit.

1. **`quiet_limit` in `[wrap]`.** Seconds from 1 to 86400, or `false` for
   no limit. The default is 60. The nudge and the line of an ended monitor
   wait for a quiet tool at most this time. After it, the line needs only
   the other rules (the field shows and is empty, no dialog, no key for 3
   seconds, 3 seconds after the last Enter, 60 seconds between two nudges).
2. **The rule is for the nudge and the line of an ended monitor.** The line
   of an ended monitor blocks the direct messages behind it (#464, item 3).
   Without the limit, a background subagent held it and each direct
   message for the whole time of the subagent, too.
3. **A held direct message keeps the old rule** (`when_busy = "hold"` or
   `input_when_busy = false`). These settings are for a tool that loses
   input during a turn. A held line that went into a turn after the limit
   would get no Enter and would not be typed again: it would be lost from
   the session (it stays in the log). The nudge stays behind a held direct
   message, by the order of the log. A held line that becomes older than
   15 minutes gives a nudge, and that nudge has the limit. Thus a held
   direct message under a background subagent reaches the session as a
   nudge after at most about 16 minutes.
4. **One clock for the waiting lines.** The clock starts when a line begins
   to wait for any rule (also behind a dialog or text of the user), and
   runs while lines wait. Thus the lines behind a line that went after the
   limit do not wait for the limit again. When coor types the last waiting
   line, the clock stops, so a line that arrives before its Enter gets a
   new clock. The clock counts all waiting, so a nudge that waited behind a
   long text of the user can go 3 seconds after the user sends the text,
   also into the turn that the text starts. This is the same cost as below.
5. **The default of 60 seconds.** The gap between two nudges is 60 seconds,
   and the clock of a nudge starts when it arrives. Thus a nudge goes at
   most about 60 seconds after its message, well below the goal of 2
   minutes. A shorter default puts more nudges into real turns; a longer
   one misses the goal with less margin.
6. **The start line tells the limit**: `waits at most 60 s for a quiet
   tool` or `waits for a quiet tool with no limit`.

## Cost

coor cannot see from the screen if the tool works on a turn or only draws
a timer. Thus during a turn that is longer than the limit, a nudge goes
into the input field. Claude Code 2.1.346 keeps it as a queued line and
gives it to the model at its next step (recorded in
`docs/decisions/464-wrap-type-when-busy.md`). The nudge has no message
text: it only says "read the log". #464 dropped "a nudge during a turn"
because it only adds a queued line. The issue accepts option 3 with this
cost. A user that does not accept it sets a higher `quiet_limit` or
`false`.

The dialog risk of #464 (a dialog that opens between the check of the
screen and the typed text) is now also there for a nudge after the limit.
The same mitigations apply: no Enter while a dialog shows, and no Enter
when the field does not show the typed line.

## Dropped

- **The limit also for a held direct message.** It loses the line in a
  tool that loses input during a turn (see item 3 above).

- **Option 1: the quiet rule ignores changes outside the input field and
  the rows above it that the profile names.** It needs the rows of the
  subagent timer for each tool and each version. The screen of a
  background subagent of Claude Code was not recorded for this work, and a
  wrong row list fails silently: the nudge waits again. A limit works for
  each tool and each screen.
- **Option 2: type a nudge as a direct message (no quiet rule), with a key
  in `[wrap]`.** It puts a nudge into each turn at once. #464 dropped it for
  this reason. `quiet_limit = 1` gives nearly the same behaviour for a user
  that wants it.
- **Detect a turn from the status line (`esc to interrupt`).** It is not
  recorded for an idle session with a background subagent, and it is a
  text of one version of one tool.

## Tests

- `deliver_limit_tests.rs`: the default is 60 s; a nudge goes into a tool
  that never stops writing after the limit and gets Enter; a quiet tool
  gets the nudge at once; no limit keeps the old rule; after the limit the
  field, dialog and key rules hold; the gap between nudges holds and a new
  nudge gets a new clock; the line of an ended monitor and the direct
  lines behind it go after the limit; a held direct line keeps the quiet
  rule with no limit and the nudge stays behind it; the notice goes after
  the limit and a held line behind it still waits; a held line that became
  old gives a nudge with the limit; a line that arrives before the Enter of
  the last line gets a new clock.
- `config.rs`: `quiet_limit` takes seconds or `false`; bad values.
- `mod_tests.rs`: the text of the start line.
- `pty_busy_tests.rs`: a fake tool in a real pseudo-terminal writes every
  100 ms and never stops, with its framed empty field. The nudge is not
  typed before the limit and is typed after it, with Enter.

Not exercised: a live run with Claude Code and a real background subagent.
The fake tool stands for the timer: a change of the screen every 100 ms
outside the input field.
