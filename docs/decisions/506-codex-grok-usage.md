# 506: preflight usage of codex and grok

Status: taken by an agent for issue #506. Not an owner decision.

## Chosen

1. **Two formats; grok from a file or a command.** `codex-sessions` reads
   the Codex session files, as the issue recommends. `usage-json` reads the
   JSON of the grok reader. The
   [issue comment](https://github.com/NeoTech/agent-swarm/issues/506#issuecomment-7723604249)
   gives the form of the only reader that works today (a script that reads
   the `/usage` screen of `grok` in a hidden tmux window):
   `{"ok": true|false, "pct": N, "reset": "December 19, 00:20", "at": "<UTC ISO>", "err": "<why>"}`.
   It recommends a file or a command as the source, so that each agent host
   can run its own reader. Both are taken: the file at `path` by default,
   and the stdout of `command` when the profile sets one. The command runs
   with the same runner as the `claude` and `agy` commands (argument list,
   no shell, own process group, `timeout`), and its output has the same
   `max_bytes` limit as the file. A failed command is usage unknown, not a
   plain WAIT, so `unknown_action` decides the same as for the file. A
   profile with both `command` and `path` is refused (one source only), and
   `codex-sessions` refuses a `command`. coor itself does not drive tmux.
   Both formats run through the same `judge` as `claude` and `agy`, so the
   85 / 95 limits, `pace_margin` and `pace_action` apply without new code.
2. **Fail closed by default.** The issue says that a missing, unreadable or
   stale file is "usage unknown" and follows `unknown_action`. The default
   `unknown_action` of claude is `full`. For codex and grok the default is
   `wait`: a file problem must never give `READY` by mistake (issue "Done
   means"). A user who wants to continue sets `unknown_action`.
3. **Default paths.** codex: `$CODEX_HOME/sessions`, else
   `~/.codex/sessions` (the issue). grok: `<grok config folder>/usage.json`,
   that is `~/.grok/usage.json`. The issue gives no grok path; the grok
   config folder is the folder that `coor agent init` already knows for the
   tool (#329), so each agent can have its own file. `path` changes both.
4. **Default `max_age`.** grok: 7200 s. The issue names an hourly operator
   script; two missed runs make the file stale. codex: 604800 s (one week,
   the window length). A Codex reading changes only when a session of that
   home runs. A short limit would stop an idle agent for ever, because only
   a session writes a new reading. This is a trade-off: another login of the
   same account can use the week between two readings of this home.
5. **A reset that has passed.** A window whose reset is in the past counts
   as 0 % with no reset time. The reading is from the window before. Without
   this rule, a full week (WAIT) would stay full in the file after the reset,
   and the agent would never start the session that writes a new reading.
   This holds only for a reset after the reading time. A reset more than
   60 s before the reading time (`at` of grok in any form, the Codex line
   time) is usage unknown: the reader saw that percent after that reset, so
   the percent or the reset is wrong. Before the third review of PR #507,
   only the grok screen form had this check; an RFC 3339 grok `reset`, a
   Codex `resets_at` or a negative `resets_in_seconds` before the reading
   gave 0 %, so a full week read as `READY`.
   A Codex line with no `timestamp` takes the file change time as its
   reading time (item 10). That time is only the latest time of the line,
   so a `resets_at` before it does not prove that the reading is after the
   reset: it is a new window (0 %), as before the third review. A negative
   `resets_in_seconds` stays usage unknown, because it counts from the
   reading time itself. Dropped: usage unknown for this case too. It gave a
   `WAIT` that lasted to `max_age` (7 days) or to a session started by hand
   (fourth review of PR #507, finding 1). The recorded Codex lines all have
   a `timestamp`.
6. **Codex: read from the end.** Session files grow to many MB. coor reads
   the newest file from its end, `max_bytes` (default 4 MiB) at a time, and
   takes the last line with a `rate_limits` key (item 7). A line longer
   than `max_bytes` is skipped: it is a tool output, not a `token_count`
   line. One run reads at most 16 times `max_bytes` (64 MiB by default);
   after that the result is usage unknown. Before the review of PR #507,
   coor read only the last `max_bytes`: a session that ended in a large tool
   output gave usage unknown, and the WAIT never stopped (no new session
   starts while the agent waits). The grok file is small: over `max_bytes`
   (64 KiB) is usage unknown, as the issue says.
7. **Codex: the newest file first.** The files of the two newest day
   folders, the newest change time first. A session that started yesterday
   can still write into yesterday's folder. Folder names are compared as
   numbers, not as text (`9` comes before `10`). A file with no
   `rate_limits` line at all is a session with no finished turn (it stopped
   before its first `token_count` event): it has used no usage that a
   reading could show, so the next newest file counts. A file with a
   reading is never replaced by an older file: a stale or full reading in
   the newest file stays the result. Without the fallback, one empty
   session stopped the agent for ever (review of PR #507, finding 4).
   A line with a `rate_limits` key is a reading, whatever its value: a
   null `rate_limits` or a null `primary` is usage unknown, and neither an
   older file nor an earlier line of the same file replaces it (second
   review of PR #507, finding 1). A login that never gets rate limits
   (for example an API key) then waits; its user sets `unknown_action`.
8. **Codex windows.** Both `primary` and `secondary` count when present.
   The label comes from `window_minutes`: 10080 is `Weekly limit` (pace
   check and host snapshot `week`), 300 is `Session limit`. A `primary`
   without `window_minutes` is weekly, as the issue describes it. The reset
   is `resets_at` (Unix seconds or RFC 3339) or `resets_in_seconds` from the
   line `timestamp`; a window with neither is usage unknown.
9. **grok: `ok`, `err` and the screen form of `reset`.** `ok` present and
   not `true` is usage unknown: a reader that fails writes a placeholder
   `pct` (for example 0), and that must never give `READY` (review of PR
   #507, finding 1). A missing `ok` is accepted, so the plain file form of
   the issue body still reads. `err` is data from the reader: coor does not
   put it into a reason (no free text from a file goes to the broker).
   `reset` is RFC 3339 or the screen form `<Month> <day>, <HH:MM>` in the
   time zone of the host, as the comment recommends (finding 2). The year
   is the one that puts the reset in the week after `at`: from 60 s before
   `at` (the screen shows minutes only) to 7 days after it (the window is
   weekly). The screen always shows the end of the current window, so a
   reset outside that week means that the reader and coor do not agree on
   the time zone or the date: usage unknown (second review of PR #507,
   finding 2). Before that review, a time up to one day before `at` counted
   as a reset that had passed (0 %), and a reader one time zone behind
   gave `READY` for a full week. A reset inside the week that has passed
   by the time of the check still counts as 0 % (item 5). A host with no
   known time zone cannot read the screen form: usage unknown, not a guess
   in UTC. `February 29` in a year with no such day is usage unknown.
   What the check cannot see: when the reset still falls in the week, a
   reader whose time zone is ahead of the host makes the reset read late
   (the window stays full longer, fail closed), and a reader behind the
   host makes it read early by the zone difference (the window counts as
   0 % up to those hours before the real reset). Only the same time zone
   for the reader and coor removes this; the protocol text says so.
10. **Time checks.** The reading time is the line `timestamp` (codex) or
   `at` (grok); codex falls back to the file change time. A time more than
   300 s in the future is usage unknown (a wrong clock or a bad writer).
   A grok `path` that is not a plain file (a named pipe, a device, a
   folder) is usage unknown before coor opens it: the open of a named pipe
   with no writer does not return (third review of PR #507, finding 2). A
   small race stays: the file can change type between the check and the
   open. Codex already keeps only plain files.
11. **No path in a reason.** The reason names `session log` or `usage file`,
    never a path (#289, #358).
12. **Module split.** `preflight_tool.rs` was at 396 lines. The tool
    resolution moved to `preflight_given.rs` (re-exported, no caller
    change). The Codex code and the shared file rules are in
    `preflight_usage_file.rs`, the grok JSON in `preflight_usage_grok.rs`.

## Dropped

- Running `grok` to read `/usage`: there is no non-interactive command, and
  coor does not read the grok credential.
- A default `unknown_action = "full"` for codex and grok: it gives `READY`
  for a missing or stale file.
- Reading the whole Codex session file without a limit: slow for a very
  large file, and the newest line is near the end.
- An age limit on "no `rate_limits`" (for example: after `max_age`, give
  `READY`): it gives `READY` with no reading. The fallback and the read from
  the end fix the cause instead.
- A fallback past a file that has a reading: an older reading can show
  less usage than the newest session used.
- Putting the `err` text of the grok reader into the reason: it is free
  text from a file.
- Guessing UTC for the screen form of `reset` on a host with no known time
  zone: the reset can be wrong by hours.
- A screen-form reset up to one day before `at` as a passed reset: it hides
  a time zone difference and gives `READY` for a full week.
- Skipping a null `rate_limits` or `primary` to an older reading: the older
  reading can show less usage than the newest session used.
- Cutting a usage command output at 64 KiB and parsing the rest: a cut
  output can lose a limit line. An output over 64 KiB is now a failed
  command (`<program> output is over 65536 bytes`), for every tool.
- The passed-reset rule (0 %) for a reset before the reading time: the
  reading contradicts itself, and it gives `READY` for a full week.
- A strict schema for the grok file (deny unknown keys): an operator tool
  that adds a key would stop each agent.
