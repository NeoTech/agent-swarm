# 576: a stopping hold at the settle limit stops the start

Issue: #576. The agent took each choice below alone. The maintainer can
overrule each entry.

## 576.1 One waiting event at the five-second limit

- **Status**: proposed.
- **Chosen**: when `Loop::settle` ends, the loop takes one event that already
  waits. It handles that event when the event is `Ended`, or when the line is
  a HOLD or FREEZE that stops this agent with no lease lookup (`HOLD all`,
  `HOLD <this agent>`, `FREEZE`, and a direct `HOLD #N`). Any other event is
  kept, and the next `Loop::pump` handles it first. `Drain::settle_for` does
  not change: it still takes no event after its limit.
- **Why**: issue #576. A `HOLD all` can wait while a slow lease lookup of an
  earlier broadcast `HOLD #N` runs past the 5 s limit. Decision 561.2 leaves
  that line for the next pump, and the session starts. A stopping hold with
  no lookup is safe to apply here. `Holds::apply` does not call the broker
  for it. The round then calls `Loop::paused`, so the status leaves `session`
  and the loop waits.
- **Dropped**: take every line that waits after the limit. One line can call
  the broker (a broadcast `HOLD #N`). The review of PR #565 refused that.
  Leave the stopping hold for the next pump, as 561.2 does. The session then
  starts, which is the defect. Put the check inside `Drain::settle_for`.
  The tests of #561 and #565 pin that function, and a slow lookup must stay
  outside it.

## 576.2 An ended monitor stops the start

- **Status**: proposed.
- **Chosen**: after `Loop::settle`, the round starts no session when
  `monitor_ended` is set. The check is before the inbox file moves.
- **Why**: issue #576. `Drain::handle` records `Event::Ended`. `Loop::round`
  checked only `paused`. One session could start with no live monitor.
- **Dropped**: end the process inside `settle`. The main loop already ends
  when `monitor_ended` is set. The round only has to start no session.

## 576.3 The session clock starts when the tool starts

- **Status**: proposed.
- **Chosen**: the seconds of a session are the time from the call of
  `session::run` to its return. The stamp of the inbox file stays the time
  before the prompt read. When the tool time is before that open time, the
  clock uses the open time.
- **Why**: issue #576. A prompt read of 90 s or more, then a fast crash with
  no RESULT line, is not a fast failure today. The fast-failure rule is about
  the tool, not the prompt read.
- **Dropped**: move the file stamp to the tool start. The inbox file moves
  before the tool plan, so its name stays the earlier time. Count the prompt
  read in the session time. That keeps the defect.
