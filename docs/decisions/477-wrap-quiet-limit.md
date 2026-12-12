# 477: `coor wrap` types a nudge like a direct message

Status: option 2 is the
[decision of the maintainer on #477](https://github.com/NeoTech/agent-swarm/issues/477#issuecomment-7661900282).
The details below (the key name, its values, the hold mode) were decided by
the worker of #477. The maintainer can change each item.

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

Option 2 of the issue: type a nudge like a direct message when the field
shows and is empty, with a key in `[wrap]` for the old rule.

1. **The default.** The nudge and the line of an ended monitor do not wait
   for a quiet tool. They need only the rules of a direct message during a
   turn (#464): the field shows and is empty, no dialog, no key for 3
   seconds, 3 seconds after the last Enter, and Enter only when the field
   shows the typed line. The gap of 60 seconds between two nudges stays.
2. **The key: `quiet_limit` in `[wrap]`.** Seconds from 0 to 86400, or
   `false`. The default is 0: no wait (item 1). `false` is the old rule:
   the nudge waits for 1.5 seconds with no output, with no limit. A number
   N is a middle way: the nudge waits for a quiet tool, but at most N
   seconds. One key gives the old rule and the middle way, so no second key
   is necessary.
3. **The rule is for the nudge and the line of an ended monitor.** The line
   of an ended monitor blocks the direct messages behind it (#464, item 3).
   If it waited for a quiet tool, a background subagent would hold it and
   each direct message for the whole time of the subagent.
4. **No change for a tool that loses input during a turn**
   (`when_busy = "hold"` or `input_when_busy = false`). The issue gives
   option 2 for a tool that keeps the line during a turn. A line that went
   into a turn of such a tool would get no Enter and would not be typed
   again: it would be lost from the session (it stays in the log). Thus
   with these settings each line keeps the old rule, and the start line
   says `waits for a quiet tool with no limit`. The built-in `claude`
   profile takes input during a turn, so the default setup has option 2.
5. **One clock for the waiting lines (only with `quiet_limit` above 0).**
   The clock starts when a line begins to wait for any rule (also behind a
   dialog or text of the user), and runs while lines wait. When coor types
   the last waiting line, the clock stops, so a line that arrives before
   its Enter gets a new clock.
6. **The start line tells the rule**: `types a nudge like a direct
   message`, `waits at most 60 s for a quiet tool` or `waits for a quiet
   tool with no limit`.

## Cost

coor cannot see from the screen if the tool works on a turn or only draws
a timer. Thus a nudge also goes into the input field during a turn.
Claude Code 2.1.346 keeps it as a queued line and gives it to the model at
its next step (recorded in `docs/decisions/464-wrap-type-when-busy.md`).
The nudge has no message text: it only says "read the log". A user that
does not accept this sets `quiet_limit = false` (the old rule) or a number
of seconds.

The dialog risk of #464 (a dialog that opens between the check of the
screen and the typed text) is now also there for a nudge. The same
mitigations apply: no Enter while a dialog shows, and no Enter when the
field does not show the typed line.

## Dropped

- **Option 3 (a limit, default 60 seconds) as the default.** The first
  version of this work chose it. The maintainer chose option 2. The limit
  stays available as a value of `quiet_limit`.
- **Option 1: the quiet rule ignores changes outside the input field and
  the rows above it that the profile names.** It needs the rows of the
  subagent timer for each tool and each version, and a wrong row list fails
  silently.
- **Option 2 also with `when_busy = "hold"`.** It loses the line in a tool
  that loses input during a turn (see item 4 above).
- **A second key (for example a boolean) for the old rule.** `quiet_limit
  = false` gives the old rule. Two keys for one rule can disagree.
- **Detect a turn from the status line (`esc to interrupt`).** It is not
  recorded for an idle session with a background subagent, and it is a
  text of one version of one tool.

## Tests

- `deliver_limit_tests.rs`: the default is 0; by default a nudge goes at
  once into a tool that never stops writing and gets Enter; by default the
  nudge keeps the field, dialog, key and gap rules; by default the line of
  an ended monitor goes at once; by default a tool that loses input during
  a turn keeps the old rule. With `quiet_limit = 60`: a nudge goes after
  the limit; a quiet tool gets it at once; `false` keeps the old rule; the
  other rules hold after the limit; the gap and a new clock; the line of an
  ended monitor; the hold mode; the new clock for a line that arrives
  before the Enter of the last line.
- `deliver_tests.rs`: the #464 tests run with `quiet_limit = false`.
- `config.rs`: `quiet_limit` takes 0, seconds or `false`; bad values.
- `mod_tests.rs`: the text of the start line.
- `pty_busy_tests.rs`: a fake tool in a real pseudo-terminal writes every
  100 ms and never stops, with its framed empty field. With the default,
  the nudge is typed while the tool writes, with Enter. With a limit, it is
  typed after the limit and not before.

Not exercised: a live run with Claude Code and a real background subagent.
The fake tool stands for the timer: a change of the screen every 100 ms
outside the input field.
