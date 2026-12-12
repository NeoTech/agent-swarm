# 446: `coor wrap` types nudges and direct messages into a session

Status: proposed (decided by the worker of #446). The maintainer accepted the
risk of item 7 on 2026-12-12. The maintainer can change each other item.

## Problem

A session gets channel messages only when the session itself runs
`coor monitor` and reads its log. An idle session reads nothing. The
operator must then type "read your messages" into each terminal. The
maintainer asked (session of 2026-12-12) for a wrapper that owns the
terminal of the tool and types into its input field (#446). The guide is
[docs/wrap.md](../wrap.md).

## Chosen

1. **An own pseudo-terminal.** `coor wrap -- <program>` starts the program
   in a pseudo-terminal of coor (crate `portable-pty`). The keys, the screen
   and the window size pass through. coor writes its own lines to the same
   terminal. It works in each terminal and needs no other program. coor
   does not read the options of the program, so a script that ends with
   `exec claude ...` works too.
2. **No broker change.** A direct message is a normal text message whose
   body starts with the word `DIRECT`, as `COUNCIL` and `ORDER` lines are.
   `coor send --direct` adds the word. The broker, the schema and the
   protocol do not change, and no deploy is necessary. The header of the
   typed line comes from the envelope that the broker writes (`from`, `seq`,
   `ts`), not from the body. The broker sets `from` from the token and
   refuses a client value for it (`worker/src/validate.ts`,
   `worker/src/channel_send.ts`).
3. **The receiver decides whom it trusts.** Only a sender in `direct_from`
   of the `[wrap]` table in the `config.toml` of the receiver gets its text
   typed. The default list is empty. A sender cannot add itself, and the
   broker keeps no list that an admin token could change. Only a message to
   the agent id of the receiver is typed, not one to a group or to `all`. An
   unknown key in `[wrap]` is an error, so that a wrong key name cannot turn
   a safety setting off without a message.
4. **A fixed nudge.** Each other line for the agent (to its id, to a group,
   a broadcast `COUNCIL` line, the expiry of its lease) gives the same fixed
   line: `[coor nudge] You have new coor messages. Read the new lines of
   <log>`. No message text is typed, so a nudge cannot carry an injection.
   The session reads the log by the normal rule: a message is data. Nudges
   join, with at least 60 seconds between two. `nudge = false` turns them
   off.
5. **Fail closed without a profile.** coor reads the screen with a terminal
   screen model (crate `vt100`) and a profile of the tool: the text at the
   start of the input line, the frame lines and the texts of a dialog. Only
   the `claude` profile is built in. It is recorded from Claude Code
   2.1.346. A tool with no profile, or a screen that does not match the
   profile, gets nothing typed. The lines stay in the log. A profile in
   `config.toml` replaces the built-in one.
6. **Hold, never interrupt.** coor types only into an empty input field
   of one row, when no dialog shows, the tool wrote nothing for 1.5
   seconds and the user pressed no key for 3 seconds. It sends Enter only
   when the field shows the typed text and the user pressed no key since.
   Else it sends no Enter and writes a `coor wrap:` line to the log. A
   direct message waits while the tool works on a turn. (Changed by #464:
   a direct message now goes in during a turn, see
   [464-wrap-type-when-busy.md](464-wrap-type-when-busy.md).) The waiting
   messages go in order, at most 50. A direct message
   older than 15 minutes is not typed: after a long stop of `coor wrap`, an
   old order must not start a turn. It gets the nudge. coor checks the age
   on arrival and again before it types, because a line can wait for hours
   behind a dialog or a turn.
7. **Accepted risk: a direct message is user input.** A typed
   `[coor direct ...]` line reaches the tool as a line of the user. This is
   the one exception to the rule "a channel message is data" (threat model,
   section 13). The maintainer accepted the risk on 2026-12-12 for the
   ability to give an order promptly. The controls are items 2, 3, 6 and the
   cleaning of the text: each control character, line end and invisible
   format character becomes a space, and the text is one logical line of
   at most 2000 characters. It can wrap on the screen. The log keeps each message and each typed line.
8. **One monitor in the same process.** `coor wrap` runs the one monitor
   of the agent and appends each line to `<home>/wrap/monitor.log`. The
   program gets `COOR_HOME` and `COOR_WRAP_LOG`. A wrapped session must not
   start `coor monitor`: a second monitor on the same cursor exits with
   code 2. The monitor starts before the program. When it ends at once (a
   different monitor holds the cursor, a refused token), `coor wrap` stops
   with exit 2 before it starts the program. A broker that coor cannot
   reach does not stop the start: the monitor connects again, as
   `coor monitor` does. A program that coor cannot start gives exit 1.
9. **A field that wraps.** A typed line that is wider than the terminal
   shows on two or more rows inside the frame of the tool. For a framed
   profile, the field is the prompt row (a frame line directly above it)
   and each row down to the next frame line. A closing frame line must be
   there. The field is empty only when it has one row and no visible text
   that is not dim. Text on any row of the field is text. coor types only
   into an empty field, so a text of the user on several rows is never
   typed into. Dropped: a field of the prompt row only. Then a long typed
   line got no Enter and held each later line (found by the live review).
10. **A visible end of the monitor.** When the monitor ends after the
    start (also after a failed log write), coor types one fixed line before
    each other waiting line: `[coor wrap] The coor monitor of this session
    ended. New messages do not arrive and leases are not renewed. Tell your
    user.` It has no reason, so no broker or message text reaches the
    session. After the program ends and the terminal is restored, stderr
    gets `coor wrap: the monitor ended: <reason>` (one line, token
    scrubbed) and, when lines still waited or got no Enter, one line with
    the count and the log path. Dropped: an end of the program when the
    monitor ends. It would stop the work of the user.
11. **No Enter after a late key.** For Enter, coor takes the lock of the
    writer to the tool first, then reads the time of the last key. The key
    thread sets that time before it takes the writer lock and holds no
    other lock then. Thus a key that came after the text stops the Enter,
    and a key that comes later is written after the Enter. The lock order
    is writer, then screen state; no thread takes them in the other order.
    Only a key of the user counts, not a report of the terminal (#459,
    [459-wrap-input-keys.md](459-wrap-input-keys.md)).
12. **The screen model cannot stop the pass-through.** `vt100` 0.16 panics
    when a resize cut a wide character. Thus coor makes a new model at each
    resize and copies the rows that fit, without a cut character. It gives
    no model to a very small window and ignores a size of 0. A panic of the
    model is caught: coor writes one log line and types nothing until the
    next resize. Dropped: `Screen::set_size` of `vt100`, and an empty model
    after a resize. Claude Code draws nothing when only the height grows
    (measured on 2026-12-12), so an idle session would get nothing typed.
13. **A resize never makes a field empty.** A smaller window can cut the text
    of the user or a dialog out of the model, and the tool can draw nothing
    after the resize. Thus a row that loses text at the new edge gets a mark
    in its last column of the model, and the mark counts as text. When a
    field that was not empty still looks empty after the copy (for example
    the dialog is cut), coor clears the model. In the two cases coor types
    nothing until the tool draws the field again.

## New dependencies

| Crate | Version | Licence | Use |
| --- | --- | --- | --- |
| `portable-pty` | 0.9 | MIT | the pseudo-terminal of the tool |
| `vt100` | 0.16 | MIT | the screen model that finds the input field |

`crossterm` (MIT, already used by `coor console`) sets the raw mode of the
terminal of the user. The `wrap` feature of `cli/Cargo.toml` holds the
three crates. It is on by default.

## Dropped

- **tmux `send-keys`.** It needs tmux on each host, and the session must
  run in a named tmux pane. The user cannot choose a different terminal.
- **`TIOCSTI`** (push a character into the input of a terminal). Linux 6.2
  and later turn it off (`dev.tty.legacy_tiocsti=0`), and it needs the
  terminal of the session.
- **The messaging socket and the channels of Claude Code.** They are a
  research preview with a framing that is not documented. They also work
  for one tool only.
- **A new envelope field for direct messages.** It needs a broker, schema
  and protocol change and a deploy of each broker. The body word does the
  same work, because the header comes from the envelope.
- **A sender list on the broker or a role for direct messages.** An admin
  token, or a leak of one, could then add senders to each receiver. The
  receiver must decide.
- **Typing the message text in a nudge.** It would make each channel
  message user input.
- **A best guess of the input field for an unknown tool.** A wrong guess
  types into a dialog or into the text of the user.
- **Interrupting a turn with Escape** to deliver an order at once. It can
  stop a tool in the middle of a change.
- **A local socket for a manual nudge.** Out of scope of the issue.

## Limits

- Not exercised on Windows. The issue puts Windows out of scope.
- The profiles of `codex`, `agy`, `pi` and `opencode` are not verified:
  these tools were not installed on the build machine. Without a profile,
  coor types nothing.
- A new version of a tool can change its screen. Then coor types nothing
  until the profile is changed.
- If `coor wrap` is killed, the terminal can stay in raw mode. `reset`
  repairs it.
- A line that gets no Enter stays in the input field. It holds each later
  line until the user sends it or removes it. Lines that still wait when
  the program ends are not typed later: their messages are in the log.
- The log file grows without a limit.
- A stolen token of an allowed sender can drive the session until the token
  is revoked. Keep `direct_from` short.

## Tests

The tests are in `cli/src/wrap/`: `classify_tests.rs` (which line is a
nudge, a direct message or nothing; the header; the cleaning; the age),
`deliver_tests.rs` (the idle, dialog, key and Enter rules; the order; the
nudge gap; the age of a held line), `screen_tests.rs` (the input field of
recorded Claude Code screens), `model_tests.rs` (a resize, a small screen, a
failure of the model), `feed_tests.rs` (the log before the action),
`mod_tests.rs` (the options) and `pty_tests.rs` (a fake tool in a real
pseudo-terminal, also the keys, the output and the window size, on Unix).
