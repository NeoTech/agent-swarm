# 464: `coor wrap` types a direct message while the tool works on a turn

Status: proposed (decided by the worker of #464). The maintainer confirmed
the goal in the session of 2026-12-12. The maintainer can change each item.

## Problem

`coor wrap` (#446) typed a line only when the tool wrote nothing for 1.5
seconds. A tool that works on a turn writes to the screen all the time (a
spinner, a timer). Thus a direct message waited for the end of the turn. A
fleet agent has turns of many minutes, and after 15 minutes a direct message
becomes a nudge. On 2026-12-12, two direct messages of 18:09:50Z were not
typed at 18:14Z: both receivers were in a turn.

The goal is the behaviour of a message between two sessions of one tool: a
receiver that works gets the message at its next step.

## Observed: Claude Code 2.1.346 during a turn

Recorded on 2026-12-12 with `claude --model haiku` in a private tmux server
(100 and 80 columns) and an attached client. The turn ran `sleep` commands
in Bash calls. Lines were typed with `tmux send-keys -l` and then Enter.

1. **Before the line, during the turn.** The input field shows. The upper
   frame line ends with the session name
   (`──── … ──── agent-swarm-debug ─`). The prompt row is `❯` and a no-break
   space with nothing after it. The spinner (`✽ Honking… (12s · ↓ 85
   tokens)`) is two rows above the field. The status line below the field
   ends with `esc to interrupt`.
2. **The typed line, before Enter.** The line shows in the field as normal
   (not dim) text after `❯`. The status line does not show
   `esc to interrupt` while the field has text.
3. **After Enter.** Claude Code keeps the line. It shows the line in the
   transcript area above the spinner, as
   `❯ <line>` on a grey background, with `⎿  Queued · ctrl+x ctrl+s to send
   now` below it. That row is not framed, so it is not the input field. The
   field is empty again, with the dim hint
   `Press up to edit queued messages` (`ESC [2m`). Thus the field reads
   `Empty`.
4. **A second line and Enter in the same turn.** Same as 3. Both lines show
   as queued, in order.
5. **When the model gets the lines.** At the next step of the turn: after
   the next tool result, both queued lines go to the model in the same
   request, each as "The user sent a new message while you were working:
   `<line>`". The turn continues. The `Queued` marks go away.

`screen::field` reads each of these screens correctly with no change. The
test `the_field_during_a_turn_is_read_as_when_idle` in `screen_tests.rs` is
made from the recorded screens 1, 2 and 3.

## Chosen

1. **A direct message ignores the quiet rule.** It is typed when the input
   field shows and is empty (one row, a dim hint is empty), no dialog
   shows, the user pressed no key for 3 seconds and the last Enter of coor
   was 3 seconds ago. The 1.5 seconds with no output are not a condition
   for it. The Enter rules do not change: Enter only when the field shows
   the typed text after the settle time, and no Enter after a key of the
   user. The 15-minute age rule and the check of the age before the typing
   stay.
2. **A nudge and the line of an ended monitor keep the quiet rule.** A
   nudge only says "read the log". A session that works reads it at the
   end of its turn. The fixed line of an ended monitor keeps its rule of
   #446.
   Replaced by #477: a nudge and the line of an ended monitor now follow
   the rule of a direct message (`nudge_when_busy`, see
   477-wrap-nudge-when-busy.md).
3. **The order.** The line of an ended monitor goes first. Then the direct
   messages, in the order of the log. Then the nudge. A direct message
   never goes before the line of an ended monitor: while that line waits
   for the end of a turn, the direct messages wait too. This keeps the
   rule of #446 ("before each other waiting line"). The case is rare: the
   monitor has ended, so no new direct message arrives.
4. **Two direct messages in one turn.** After Enter, Claude Code shows an
   empty field again (observed item 3). The second message goes after the
   gap of 3 seconds, and it also gets Enter. Both arrive in order.
5. **`when_busy` in `[wrap]`.** `"type"` (the default) or `"hold"` (the
   old rule: a direct message waits for 1.5 seconds with no output). Each
   other value is an error, as each unknown key.
6. **`input_when_busy` in `[wrap.tool.<name>]`.** `false` holds direct
   messages for that tool. Default `true`, also for a profile of the file:
   a profile of the file can replace the built-in `claude` profile, and
   that must not change the rule without a message. The built-in `claude`
   profile is `true` (observed above).
7. **The start line tells the rule.** It ends with `typed during a turn` or
   `held during a turn`, so that the log shows the rule of a session.

## Risk

A dialog can open between the check of the screen and the typed text. The
time between the check and the text is the same as before (one loop step
of 50 ms or less), but a permission dialog opens more frequently during a
turn than in an idle session. The reviewer got this case one time in two
tests with Claude Code 2.1.346: the dialog opened 0.2 s after the text.
Claude Code kept the input field below the dialog with the text in it, so
coor sent Enter. Claude Code kept the line until the dialog had its
answer. No answer of the dialog was selected. Text that a person types
into an open dialog goes to the field in the same way. This is the
behaviour of one version of one tool: a different tool can give the
characters to the dialog, and a character can then select an answer. The
screen model has no support for synchronized output, so it can read a
screen that is not complete: the result is the same case. A session with
`--dangerously-skip-permissions` has no permission dialog. A user that does
not accept the risk sets `when_busy = "hold"`.

## Dropped

- **Interrupt the turn with Escape** and then type. It delivers at once,
  but it can stop a tool in the middle of a change. The queue of the tool
  gives the message at the next step without this cost.
- **The messaging socket of Claude Code.** It works for Claude Code only,
  and its framing is not documented.
- **A direct message that waits only for a pause of the spinner.** Claude
  Code redraws the spinner and its timer during the whole turn, so such a
  pause does not come.
- **Typing a nudge during a turn.** The session reads the log at the end of
  its turn. A nudge during a turn only adds a queued line.

## Live run (2026-12-12)

`target/debug/coor wrap -- claude --model haiku` with a mock broker from
`cli/tests/common/mod.rs`, in a private tmux server. `direct_from` listed
the sender.

- `when_busy` not set (`"type"`). A turn of six `sleep 12` calls started at
  18:24:43. DIRECT seq 1 arrived at 18:25:00: the log has
  `coor wrap: typed: [coor direct · from gh-1.boss · seq 1 · ...]` at
  18:25:00.7, and Claude Code queued it at 18:25:00.5. DIRECT seq 2
  arrived at 18:25:08 and was queued at 18:25:08.2. A plain message (seq
  3, a nudge) arrived at 18:25:08.7. The model got both direct lines at
  18:25:10.8, after the result of the second `sleep`. The turn ended at
  18:26:06 with the reply `DONE FLAMINGO NARWHAL` (the two words that the
  direct messages asked for). The nudge was typed at 18:26:08, after the
  end of the turn.
- `when_busy = "hold"`. A turn of five `sleep 12` calls started at
  18:26:49. DIRECT seq 4 arrived at 18:27:00. It was typed at 18:27:58.9,
  after the end of the turn at 18:27:57, and started a new turn.

## Tests

- `deliver_tests.rs`: a direct line is typed while the tool writes, and a
  nudge is not; `when_busy = "hold"` gives the old rule; a busy tool still
  needs an empty field and no key; two direct lines in one busy turn both
  get Enter, in order; a key of the user stops Enter during a turn; a
  direct line never goes before the line of an ended monitor; an old
  direct line in a turn gives a nudge that waits.
- `config.rs`: `when_busy`, `input_when_busy` and bad values.
- `screen_tests.rs`: the recorded screens of a turn.
- `pty_busy_tests.rs`: a fake tool in a real pseudo-terminal writes a
  spinner every 100 ms and keeps its framed empty field. Two direct lines
  arrive while the spinner runs. The nudge arrives only after the spinner
  stops.
