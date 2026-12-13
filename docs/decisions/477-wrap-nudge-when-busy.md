# 477: `coor wrap` types a nudge while the tool writes to the screen

Status: proposed. The maintainer chose the option on 2026-12-12 (issue
comment: "type a nudge like a direct message when the field shows and is
empty, with a key in `[wrap]` for the old rule"). The worker of #477 chose
the details below. The maintainer can change each item.

## Problem

`coor wrap` typed a nudge only after 1.5 seconds with no output of the tool.
Claude Code 2.1.346 redraws the time of a running background agent each
second, also in an idle session. In the field case a nudge waited 26 to 37
minutes. A direct message did not have this problem: since #464 (0.1.15) it
is typed while the tool writes, and Claude Code queues it.

## Chosen

1. **A nudge follows the rule of a direct message.** It is typed when the
   input field shows and is empty, no dialog or menu shows, the user pressed
   no key for 3 seconds and the last Enter of coor was 3 seconds ago. The
   1.5 seconds with no output are not a condition. This is true when the
   profile takes input during a turn (`input_when_busy`, default `true`)
   and `nudge_when_busy` allows it.
2. **The key `nudge_when_busy` in `[wrap]`.** `"type"` (the default) or
   `"hold"` (the old rule: wait for 1.5 seconds with no output). Each other
   value is an error (exit 2), as for `when_busy`. The name and the values
   are the same as `when_busy`, which governs direct messages, so the two
   keys read as a pair. `input_when_busy = false` of a profile holds both.
3. **The line of an ended monitor follows the rule of the nudge.** Before,
   it waited for a quiet tool, and the direct messages waited behind it. With
   a background agent this could hold the notice and each direct message
   until the agent ended. The notice is fixed text of coor with no message
   text, the same kind of line as a nudge, so it takes the same rule and
   the same key. It is urgent: the leases are not renewed.
4. **The order stays.** The line of an ended monitor, then the direct
   messages, then the nudge. With `when_busy = "hold"` and
   `nudge_when_busy = "type"`, a direct message that waits for the end of
   a turn also holds the nudge.
5. **The nudge rules stay.** One nudge for all lines that arrived before
   it; the same lines never give a second nudge, also when the nudge got no
   Enter. Two nudges are at least 60 seconds apart (more during turns; see
   "Bounds"). Lines that arrive in
   the 60 seconds join into one owed nudge. `nudge = false` types no nudge.
   The Enter rules (the compare of #453, the late Enter of #476) do not
   change.
6. **The start line tells both rules.** For example
   `... 1 direct sender(s), typed during a turn · nudge typed during a turn`.
   The second part is `nudge held during a turn` or `nudge off`.

## Consequence: a nudge in the middle of a task

A nudge typed during a turn is visible: a person at the keyboard sees the
`[coor nudge]` line appear in the input field after 3 seconds with no key.
Claude Code queues it and gives it to the model at the next tool result.
The model then reads the log in the middle of its task. In the live run
(b) below, the model read the log, said that it treats the line as data,
and continued the task.

The review found a larger cost with Claude Code 2.1.346. A nudge queued
during one long foreground command (`bash soak.sh 200`) made Claude Code
move that command to the background about 17 seconds later ("so that a
message that arrived while it was running can reach you"). The model read
the log and ended its turn. Then each next nudge (60-second gap, messages
each 20 seconds) started a new turn in the now idle session: 5 nudges for
10 messages in 200 seconds. Queued nudges did not collect. Thus the cost is:
a foreground command becomes a background task, and one model turn for each
60 seconds while messages keep coming.

## Bounds

1. **Back-off.** After a nudge that coor typed while the tool wrote to the
   screen (not quiet for 1.5 seconds), the gap to the next nudge doubles:
   60, 120, 240, 480 seconds, at most 10 times the base gap (600 seconds).
   A nudge typed into a quiet tool, or a key of the user after the last
   nudge, sets the gap back to 60 seconds. Reason: a session that gets
   messages each 20 seconds gets 5 nudges and turns in the first 10
   minutes, not 10. A person at the keyboard gets the normal gap. The
   state is three values (`cli/src/wrap/pace.rs`) and depends only on the
   times, so a test can pin it.
2. **Queued-line hint.** No nudge is typed while the field shows the
   queued-line hint of the profile (`Press up to edit queued messages` in
   the built-in `claude` profile; a profile of the file gets the bound when
   its `hint` list has this text). A line of coor or of the user already
   waits in the queue of the tool, and the model gets it at its next step,
   where it can also read the log. A direct message is not held: it is an
   order, and the tool keeps it in order after the queued line. The notice
   of an ended monitor is not held either: it is rare and urgent.

Neither bound writes a new log line: the `typed:` lines of the log show the
times of the nudges.

Dropped:

- **No nudge for the rest of a turn after a busy nudge.** coor cannot see
  the end of a turn: the timer of a background agent makes an idle session
  look busy. This is the defect of this issue again.
- **A fixed longer gap during a turn.** It delays the first nudge of an
  idle session with a background agent, which looks busy too.
- **A back-off that also counts direct messages.** A direct message is an
  order of a trusted sender; it must not wait.
- **A new profile key for the queued-line hint.** The text is already in
  `hint` of the built-in profile. Another change of #483 touches the
  profile keys.
- **A log line for each held or delayed nudge.** The hint can show for
  many seconds, and the loop runs each 50 ms.

## Risk

A dialog that opens between the check of the screen and the typed text
gets the characters (see 464-wrap-type-when-busy.md, "Risk"). For a nudge
and the line of an ended monitor these are fixed characters of coor, not
text of a sender. In a tool that gives characters to a dialog, a character
can still select an answer. Claude Code 2.1.346 keeps the text in the input
field below the dialog (tested for #464). A session with
`--dangerously-skip-permissions` has no permission dialog.

## Dropped

- **Wait only for a quiet input field area.** Claude Code redraws the timer
  of a background agent below the field and the spinner above it. A screen
  area rule needs a model of the layout of each tool.
- **A separate key for the notice.** One more key for a rare line. The
  notice is fixed text, as the nudge.
- **Keep the notice on the quiet rule.** It could block the direct
  messages behind it for as long as a background agent runs.
- **One nudge for each turn.** coor cannot see the end of the queue of the
  tool, and a background agent makes "the end of a turn" invisible. A
  nudge that waits for it is the defect of this issue.
- **A longer fixed nudge gap during a turn.** It delays the first nudge in
  an idle session with a background agent, which reads as busy. The
  back-off of "Bounds" starts at 60 seconds.

## Live run (2026-12-12)

`COOR_WRAP_TRACE=1 target/debug/coor wrap --tool claude -- claude --model
haiku --dangerously-skip-permissions` in a private tmux server with an
attached client, a scratch folder, and a mock broker from
`cli/tests/common/mod.rs`. Claude Code 2.1.346. The times are from the
session transcript (`.jsonl`).

- (a) Idle session with a running background agent (its timer row below
  the field changed each second; a background shell alone did not redraw
  the screen). A plain message to the agent id was sent at 23:30:11.8. The
  nudge was submitted at 23:30:12.1 and the model read the log at 23:30:13.
- (b) A turn of four `sleep 10 && echo ...` calls started at 23:31:07. A
  plain message was sent at 23:31:15.5. Claude Code queued the nudge at
  23:31:15.8 and gave it to the model with the first tool result at
  23:31:18.5. The model read the log at 23:31:19.9, continued with the
  other three calls and ended the turn at 23:31:54.
- (c) `nudge_when_busy = "hold"`, a new session with a background agent of
  about 60 seconds. A plain message was sent at 23:33:02.3. The background
  agent ended at 23:33:51. The nudge was submitted at 23:33:54.0: it waited
  52 seconds for the quiet screen.

## Tests

- `deliver_busy_tests.rs`: a nudge is typed while the tool wrote 0 to
  1499 ms ago; `"hold"` gives the old rule; a profile with
  `input_when_busy = false` gives the old rule (also for the notice); the
  notice follows the nudge rule and the direct lines follow it in the same
  turn; a held direct line holds the nudge; a busy nudge needs an empty
  field and no key; no second nudge for the same lines and none inside the
  60 seconds; a nudge with no Enter is not typed again.
- `deliver_busy_tests.rs` (bounds): the gap doubles after busy nudges and
  a nudge into a quiet tool ends it; a key of the user sets the base gap;
  no nudge while the queued-line hint shows, but a direct line goes.
- `pace.rs`: the gap sequence 120, 240, 480, 600, 600; the key reset; the
  queued-line hint of the built-in profile.
- `config.rs`: `nudge_when_busy`, its default and bad values.
- `mod_tests.rs`: the start line names both rules.
- `pty_timer_tests.rs`: a fake tool in a real pseudo-terminal redraws a
  timer row each second above or below its empty framed field. The nudge
  arrives while the timer runs. With `"hold"` it arrives only after the
  timer stops.
