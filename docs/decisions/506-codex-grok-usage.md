# 506: preflight usage of codex and grok

Status: taken by an agent for issue #506. Not an owner decision.

## Chosen

1. **Two file formats, no command.** `codex-sessions` reads the Codex
   session files, as the issue recommends. `usage-json` reads the file
   `{"pct": N, "reset": "<RFC 3339>", "at": "<RFC 3339>"}` that an operator
   tool writes, as the issue recommends for grok. Both run through the same
   `judge` as `claude` and `agy`, so the 85 / 95 limits, `pace_margin` and
   `pace_action` apply without new code.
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
6. **Codex: read the tail only.** Session files grow to many MB. coor reads
   the last `max_bytes` (default 4 MiB) and takes the last line with a
   `rate_limits.primary` object. A tail without one is usage unknown. The
   grok file is small: over `max_bytes` (64 KiB) is usage unknown, as the
   issue says.
7. **Codex: the newest file.** The newest change time among the
   `*.jsonl` files of the two newest day folders. A session that started
   yesterday can still write into yesterday's folder. Folder names are
   compared as numbers, not as text (`9` comes before `10`).
8. **Codex windows.** Both `primary` and `secondary` count when present.
   The label comes from `window_minutes`: 10080 is `Weekly limit` (pace
   check and host snapshot `week`), 300 is `Session limit`. A `primary`
   without `window_minutes` is weekly, as the issue describes it. The reset
   is `resets_at` (Unix seconds or RFC 3339) or `resets_in_seconds` from the
   line `timestamp`; a window with neither is usage unknown.
9. **Time checks.** The reading time is the line `timestamp` (codex) or
   `at` (grok); codex falls back to the file change time. A time more than
   300 s in the future is usage unknown (a wrong clock or a bad writer).
10. **No path in a reason.** The reason names `session log` or `usage file`,
    never a path (#289, #358).
11. **Module split.** `preflight_tool.rs` was at 396 lines. The tool
    resolution moved to `preflight_given.rs` (re-exported, no caller
    change). The file code is in `preflight_usage_file.rs`.

## Dropped

- Running `grok` to read `/usage`: there is no non-interactive command, and
  coor does not read the grok credential.
- A default `unknown_action = "full"` for codex and grok: it gives `READY`
  for a missing or stale file.
- Reading the whole Codex session file: slow for a large file, and the
  newest line is at the end.
- A strict schema for the grok file (deny unknown keys): an operator tool
  that adds a key would stop each agent.
