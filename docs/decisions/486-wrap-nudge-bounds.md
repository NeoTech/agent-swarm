# 486: bounds for a nudge into a tool that writes to the screen

Status: the two bounds are the decision of the maintainer on #486
(2026-12-13). The details below (how the gap combines with `quiet_limit`,
the reset rules, the hint source) were decided by the worker of #486. The
maintainer can change each item.

## Problem

Since #477 (`quiet_limit`, docs/decisions/477-wrap-quiet-limit.md) a nudge
goes into the empty input field also while the tool writes to the screen.
The review of the closed PR #484 ran Claude Code 2.1.346 with one long
foreground command (`bash soak.sh 200`) and a message to the agent each 20
seconds:

- A person at the keyboard sees the `[coor nudge]` line appear in the input
  field after 3 seconds with no key, also during a turn.
- Claude Code queued the nudge. About 17 seconds later it moved the
  foreground command to the background ("so that a message that arrived
  while it was running can reach you"). The model read the log and ended
  its turn.
- Each next nudge (60-second gap) started a new turn in the now idle
  session: 5 nudges and 5 turns for 10 messages in 200 seconds.
- Queued nudges did not collect.

The cost: a foreground command becomes a background task, and one model
turn for each 60 seconds while messages keep coming.

## Chosen

1. **The gap doubles after a nudge into a tool that writes.** A nudge that
   coor typed while the tool was not quiet for 1.5 seconds (it went by the
   `quiet_limit` rule) doubles the gap to the next nudge: 60, 120, 240,
   480 seconds, at most 10 times the base gap (600 seconds). The state is
   the base gap, the gap and the time of the last nudge
   (`cli/src/wrap/pace.rs`); it depends only on the times.
2. **Reset.** A nudge into a quiet tool sets the gap to 60 seconds. A key of
   the user after the last nudge sets it to 60 seconds: a person works with
   the session and sees the nudges.
3. **A quiet tool needs only the base gap.** The doubled gap holds only a
   nudge into a tool that writes. A quiet tool gets the nudge after 1.5
   seconds with no output and 60 seconds after the last nudge, as before.
4. **The gap and `quiet_limit` do not fight.** Both are conditions: the
   gap counts from the last nudge, the clock of `quiet_limit` from the
   start of the wait of the line (as in #477). The longer one counts, so
   the wait of the next nudge into a tool that writes is about
   max(gap, `quiet_limit`). With `quiet_limit = false` no nudge goes into a
   tool that writes, so the gap stays 60 seconds and nothing changes.
5. **No nudge while a line waits in the queue of the tool.** While the
   field shows the queued-line hint of the profile, coor types no nudge. A
   line of coor or of the user waits in the queue, and the model gets it at
   its next step, where it can also read the log. The hint is
   `Press up to edit queued messages` (Claude Code 2.1.346, recorded for
   #464). It comes from the `hint` list of the profile: the built-in
   `claude` profile has it, and a profile of the file gets the bound when
   its list has the same text. A direct message is not held: it is an order
   of a trusted sender, and the tool keeps it in order after the queued
   line. The line of an ended monitor is not held: it is rare and urgent.
6. **No new log line.** The `typed:` lines of the log show the times of the
   nudges.

A second agent ran the same test with the bounds on the branch of PR #484
(there a nudge went at once, as with the default `quiet_limit = 0`): 4
nudges, the second after 120 seconds. This branch was not run live.

## Cost of the bounds

An idle session with a long background subagent counts as a tool that
writes: the timer of the subagent changes the screen each second. There the
second nudge comes after 120 seconds, and a later one can wait up to 10
minutes. A key of the user in the session, or the end of the subagent,
sets the gap back to 60 seconds. `docs/wrap.md` says this.

## Dropped

- **Type a nudge at once, as a direct message, with a key for the old rule**
  (closed PR #484). The maintainer kept the `quiet_limit` rule of #478.
- **No nudge for the rest of a turn after a nudge into a busy tool.** coor
  cannot see the end of a turn: the timer of a background subagent makes an
  idle session look busy. That was the defect of #477.
- **A fixed longer gap.** It also delays the first nudge in an idle session
  with a background subagent.
- **A back-off that also counts direct messages.** A direct message must
  not wait.
- **A new profile key for the queued-line hint.** The text is already in
  `hint` of the built-in profile, and #483 changes the profile keys.
- **A log line for each held or delayed nudge.** The hint can show for many
  seconds, and the loop runs each 50 ms.

## Tests

- `deliver_pace_tests.rs`: the gap doubles to 120, 240, 480, 600 and 600
  seconds; a quiet tool gets the base gap and ends the back-off; a key of
  the user sets the base gap; with `quiet_limit = 300` and `60` the longer
  of the gap and the limit counts; `quiet_limit = false` gives no back-off;
  no nudge while the queued-line hint shows, but a direct line and the
  notice go; a profile with no queued hint is not held.
- `deliver_limit_tests.rs`: two tests now expect the gap of 120 seconds
  after a nudge into a busy tool.
- `pace.rs`: the gap sequence, the key reset, the base gap for a quiet
  tool, and the queued-line hint of the built-in profile.
