# 480: channel delivery for `coor wrap` (Claude Code)

Status: the maintainer decided on 2026-12-17 to build the channel mode as an
option of `coor wrap` for Claude Code
([issue comment](https://github.com/NeoTech/agent-swarm/issues/480)). Typed
input stays the default and the only path for each other tool. The details
below were decided by the worker of #480 under the Autonomous Work Law. The
maintainer can change each item. The evidence is in the
[spike record](480-wrap-channel-spike.md).

## Problem

`coor wrap` types a line into the input field of the tool. This depends on
the screen, the window size, the keys of the user and the speed of the host
(#459, #464, #476, #477). The spike showed that a Claude Code channel (an MCP
stdio server that sends `notifications/claude/channel`) starts a turn in an
idle session and reaches a busy session at its next tool result, with
nothing typed.

## Chosen

1. **`coor channel`, a new subcommand in the same binary.** A stdio MCP
   server in plain Rust with `serde_json`. No new dependency and no MCP
   SDK. It answers `initialize` with the revision of the client, but with
   `2025-06-18` when the client asks for `2026-07-28` or later (a server
   that takes `2026-07-28` is not registered as a channel). It declares only
   `experimental["claude/channel"] = {}`, answers `ping`, answers each other
   request with "method not found" (-32601), and ignores each other
   notification. A line that is not JSON gets a parse error (-32700). A
   line longer than 1 MiB gets an error and its bytes are dropped. The
   `instructions` follow the section "Under coor wrap" of the skill.
2. **The server runs no monitor.** `coor wrap` keeps the one monitor, the
   log and the cursor of the monitor. The log line is written before the
   cursor moves (docs/protocol.md, section 8), as for typed input.
3. **The hand-off is a folder of files: `<home>/wrap/channel-<pid>/`.**
   `coor wrap` appends one JSON line for each event to `events.jsonl`. The
   server reads the file from a byte cursor, writes the event to Claude
   Code, and then stores the cursor in `cursor` by a write to a temporary
   file and a rename. A new start of the server in the same session
   continues from the cursor: an event that went is not sent again, and an
   event that waited is not lost. The folder has mode 0700 and each file
   0600 on Unix (the open of `log_file.rs`). `coor wrap` removes the folder
   at the end.
4. **The checks stay in `coor wrap`, before the hand-off.** The monitor
   thread runs `classify::classify` as for typed input: the allow-list
   `direct_from`, `DIRECT`, the agent id of the receiver, the envelope
   check and the 15-minute rule. The same `Action` decides the event. A
   direct event carries the cleaned body of the typed line without its
   header. The `meta` values (`kind`, `from_agent`, `seq`, `ts`) come from
   the envelope only. The server cleans each value again and checks the
   age again before it sends (an old direct event becomes the nudge).
5. **Opt-in.** `deliver = "channel"` in `[wrap]` or `--deliver channel`. The
   flag wins. The default stays `"type"`. An unknown value is an error, as
   each unknown key of `[wrap]`.
6. **Only the `claude` profile.** With an other profile, or none, coor
   refuses before the start (exit 2).
7. **The MCP config names the binary by its absolute path**
   (`std::env::current_exe`) under the server name `coor`. coor writes it
   itself and adds `--mcp-config <file>` and
   `--dangerously-load-development-channels server:coor` at the end of the
   program words. A start script must pass `"$@"` to claude.
8. **coor does not answer the development-channel dialog.** The spike
   proposed one Enter at start. A "dangerously" dialog is the decision of
   the user, and a person starts `coor wrap`. The start line tells the user
   to accept it.
9. **A bounded wait for a ready server.** The server writes a ready mark
   with the time after `notifications/initialized` and each 2 seconds. With
   no fresh mark within `channel_wait` seconds (default 120, from 1 to
   3600), `coor wrap` writes the closed mark, waits 300 ms, and gives each
   line that no server read to the typed delivery, in order. Each later
   line is typed. A mark older than 10 seconds starts the wait again (a
   server that stopped). One log line tells each change.
10. **Nudges in a row are one event.** Each one says "read the log".
11. **One reader for each folder.** The server takes the advisory lock of
    `reader.lock` in the hand-off folder with `std::fs::File::try_lock`
    after `notifications/initialized`, as the monitor cursor does
    (`cli/src/cursor.rs`). Only the holder reads the events, writes the
    cursor and the ready mark, and removes the ready mark at its end. A
    second server on the same folder (a second `claude` with the same
    `--mcp-config`) answers `initialize` and `ping`, writes one stderr
    line, sends no event, and tries the lock again at each poll (100 ms).
    The operating system releases the lock when the holder ends, also after
    a kill, so a dead holder never blocks a new server: the next holder
    reads the cursor after it took the lock and continues with no gap. An
    event that the dead holder sent but did not record comes again (the
    first window of the limits). A failed lock (not "held by an other") also sends
    nothing: no lock means no protection.
12. **Only `coor wrap` makes the folder.** The server opens each file of
    the folder with no folder creation. When the folder or `events.jsonl`
    is gone, the server writes one stderr line and ends with exit code 0.

## Duplicate windows

The delivery is at least once. A line can arrive two times in three
windows. Each is short or needs a fault:

- The server is killed between the write of an event and the write of its
  cursor: a new server sends that event again.
- `coor wrap` changes to typed input in the same 300 ms in which a server
  sends an event: one event and one typed line.
- The write of the server to Claude Code blocks for longer than the stale
  limit (10 seconds) plus `channel_wait`: `coor wrap` changes to typed
  input and types the line, and the blocked event can also arrive later.

After a SIGTERM or a SIGKILL of the server, the `ready` mark stays for up to
the stale limit (10 seconds) before `coor wrap` sees the stop. Nothing is
lost: the events wait in `events.jsonl`.

## Why

- One monitor and one cursor: two monitors on one cursor end one of them
  (#446), and the log must stay the record.
- Files are portable: `std` has no local socket on Windows, and a pipe to
  a process that Claude Code starts is not possible from `coor wrap`. A
  byte cursor and a rename are the method that the proof of concept
  verified.
- A ready mark with a time detects a server that never started and a
  server that died, with no process check that differs on each platform.

## Not detected

Claude Code gives no acknowledgement. A session that started the server but
did not register it as a channel (no flag, a refused `--channels`, an
organization policy) drops each event silently. The `initialize` request is
the same in each case, so the server cannot see it. The text stays in the
log. docs/wrap.md says this to the user.

## Dropped

- **A local socket or a named pipe.** Not portable with `std`. A crate for
  it is a new dependency for a small gain.
- **The server tails `monitor.log` itself** (the proof of concept). It then
  needs the classification and the allow-list a second time, and a second
  copy of the trust rules can drift.
- **An answer to the dialog by coor.** See item 8.
- **A screen check for the startup notice or a transcript read** to detect
  a refused channel. Both depend on text of Claude Code that can change, and
  the transcript is not public documentation.
- **`--strict-mcp-config`.** It removes the other MCP servers of the user.
- **The flag name `--channel`.** It is the settings option of the broker
  channel (`--channel <owner/repo>`) of each command. `--deliver
  <type|channel>` has the same words as the key.
- **An acknowledgement tool (`coor_seen`).** Not needed for the first
  build (spike record).
- **Permission relay.** A coor message must not approve a tool call.

## Tests

- `cli/src/wrap/channel/*_tests.rs`: the handshake and the exact event
  shape, malformed and too long lines, the restart of the server with no
  duplicate and no loss, two servers on one folder (each event one time,
  the take-over), a gone folder, the closed mark, the change to typed
  input, the MCP config and the added arguments.
- `cli/tests/wrap_channel.rs`: the real `coor wrap` with the mock broker
  and a fake claude in a pseudo-terminal that starts the server of the MCP
  config: a direct message and a nudge arrive as events with the right
  `meta` and nothing is typed; a sender outside `direct_from` gives only a
  nudge; with no server the line is typed; an other tool is refused.
  `cli/tests/wrap_channel/reader.rs`: two real server processes on one
  folder, a kill of the reader, the take-over with no duplicate and no gap,
  and the end of the server when the folder is gone.
- A real `claude`: the manual check in docs/wrap.md, "Check it with a real
  claude".
