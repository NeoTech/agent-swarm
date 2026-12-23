# 576: a stopping hold at the settle limit stops the start

Issue: #576. The agent took each choice below alone. The maintainer can
overrule each entry.

## 576.1 One waiting event at the five-second limit

- **Status**: proposed.
- **Chosen**: when `Loop::settle` ends, the loop takes one event that already
  waits, and handles it at once. So `HOLD all`, `HOLD <this agent>`,
  `FREEZE`, a direct `HOLD #N` and `Ended` stop this start, and a direct
  message goes into the inbox file of this session. The one exception is a
  broadcast `HOLD #N`: it needs a lease lookup at the broker. The loop writes
  that line to `pending.jsonl` in the agent folder at once, and the next
  `Loop::pump` (also after a restart) handles it first, then deletes the
  file. When the file cannot be written, the loop handles the line now, with
  the lookup. `Drain::settle_for` still takes no event after its limit.
- **Why the disk**: the monitor channel is a rendezvous channel. When the loop
  takes a line, the send of the monitor returns, and the monitor can move its
  cursor past the line. A line kept only in memory is lost when the process
  ends before the next pump (review of PR #580). The inbox file and
  `pending.jsonl` are on the disk, so a restart has the line. A restart
  between the handling of `pending.jsonl` and its deletion handles the line
  a second time: a hold is replaced, not added, and the inbox gets the line
  twice. A second inbox line is better than a lost hold.
- **A kept line that fails** (review 2 of PR #580): a line of
  `pending.jsonl` whose holds or inbox write fails stays in the file. While
  a kept line is not handled (it cannot be read, written or deleted), each
  newer line from the monitor waits behind it (see "Newer lines while a line
  waits" below). So an old `HOLD #N` cannot come after a newer `GO` of the
  same sender. The loop pauses with the reason
  `a line in pending.jsonl is not handled yet`, so no session starts with
  no listener. Each pump tries the file again; the pause ends when it is
  handled.
- **A new line that fails** (review 3 of PR #580): each line from the monitor
  whose holds or inbox write fails goes to `pending.jsonl` too, at the limit
  and in each pump. Each newer line then waits behind it. A
  scoped hold goes to the inbox only after a good holds write, so a retry adds
  it one time. The retry writes the holds table first: a `GO` that ended a hold
  only in memory is then on the disk. When `pending.jsonl` cannot be written
  either (a full or a read-only disk, review 6 of PR #580), the line stays in
  memory, the loop still pauses, each newer line waits behind it, and the next pump
  handles it before each newer line. A restart before then loses that line,
  and the log says so. Dropped: a line that is lost at once and a loop that
  takes newer lines before it.
- **Newer lines while a line waits** (review 8 of PR #580): the loop keeps
  taking events from the monitor while a kept line is not handled. A new
  line goes to the in-memory list `Kept::later`. Each pump handles it after
  the lines in memory and in `pending.jsonl`, in the order of arrival, and
  stops at the first line that fails. Notes and `Ended` are handled at once.
  Why: the monitor channel is a rendezvous channel. A loop that takes no event
  stops the monitor thread in its send, so its heartbeat stops and the leases
  of the running session expire after 15 min (a double lease). The list
  holds at most 4096 lines (`LATER_MAX`; a body is at most 8 KiB). A line
  after the limit is not kept: the log line starts `monitor: LOST` and names
  its seq. A restart loses the list: the monitor moved its cursor past each
  line in it. Dropped: stop taking events (the leases expire), write each
  newer line to `pending.jsonl` (the disk fault that holds the first line
  often fails that write too), and stop taking events at the limit (the
  leases expire again).
- **A line handled one time** (review 4 of PR #580): the loop keeps the seq
  of each kept line that it handled in this process. When the update of
  `pending.jsonl` fails, the next pump does not handle that line again. When
  the monitor sends the same seq again (its cursor write failed), the loop
  ignores it and logs it. One agent reads one channel, so a seq names one
  message. The set is in memory only: the restart case above stays.
  Dropped: look for the line in the inbox file. A session moves that file,
  so the check misses a line that a session took.
- **Why**: issue #576. A `HOLD all` can wait while a slow lease lookup of an
  earlier broadcast `HOLD #N` runs past the 5 s limit. Decision 561.2 leaves
  that line for the next pump, and the session starts. A line with no lookup
  is safe to handle here. `Holds::apply` does not call the broker for it. The round then calls `Loop::paused`, so the status leaves `session`
  and the loop waits.
- **Dropped**: take every line that waits after the limit. One line can call
  the broker (a broadcast `HOLD #N`). The review of PR #565 refused that.
  Leave the stopping hold for the next pump, as 561.2 does. The session then
  starts, which is the defect. Keep the waiting line only in memory: a
  restart loses it. Hold the send of the monitor until the loop wrote the
  line: that changes the delivery path of the monitor. Put the check inside
  `Drain::settle_for`.
  The tests of #561 and #565 pin that function, and a slow lookup must stay
  outside it.

## 576.2 An ended monitor stops the start

- **Status**: proposed.
- **Chosen**: after `Loop::settle`, the round starts no session when
  `monitor_ended` is set. The check is before the inbox file moves.
- **Why**: issue #576. `Drain::handle` records `Event::Ended`. `Loop::round`
  checked only `paused`. One session could start with no live monitor.
- **Status**: the round already set the `session` status. The loop ends
  after this round, so the check sets the status to `stopped` (review 2 of
  PR #580). The broker does not show a session that never started. The
  status text is fixed. The reason goes to the local log only, because a
  monitor error can name a local path (review 5 of PR #580).
- **Dropped**: end the process inside `settle`. The main loop already ends
  when `monitor_ended` is set. The round only has to start no session.

## 576.3 The session clock starts when the tool starts

- **Status**: proposed.
- **Chosen**: the seconds of a session are the time from the call of
  `session::run` to its return, on the monotonic clock (`Instant`). The
  stamp of the inbox file stays the wall-clock time before the prompt read.
  A step of the wall clock does not change the session length (review 5 of
  PR #580: a step back made a 95 s session look like 75 s).
- **Why**: issue #576. A prompt read of 90 s or more, then a fast crash with
  no RESULT line, is not a fast failure today. The fast-failure rule is about
  the tool, not the prompt read.
- **Dropped**: move the file stamp to the tool start. The inbox file moves
  before the tool plan, so its name stays the earlier time. Count the prompt
  read in the session time. That keeps the defect.
