# 541: run `coor preflight` in `coor wrap`

Status: taken by an agent for issue #541. The maintainer can change any
item.

## Problem

`coor preflight` runs host, usage and weekly pace checks (#385), returning
`READY full`, `READY review-only` or `WAIT <reason> [retry=<s>]`. Only
`coor agent run` ran preflight; interactive tools under `coor wrap` (such as
Codex or Claude reviewers) never ran it, so nothing in coor paced them.

## Chosen

1. **Same checks via `coor preflight --tool <tool>`.** When `[wrap] preflight`
   is true (the default) and the resolved tool matches one of the preflight
   tools (`claude`, `agy`, `codex`, `grok`), `coor wrap` spawns the current
   `coor` binary with `preflight --tool <tool> --home <home>` (and any
   `--worker-url`, `--channel` or `--agent-id` flags). Unknown program names
   without `--tool` skip preflight instead of failing with `unknown --tool`.
   `[wrap] preflight = false` disables the check for a home (used by tests or
   unpaced scripts).
2. **Startup gate before the monitor and program start.** Before opening the
   monitor stream or spawning the program, `coor wrap` runs preflight in a
   loop. `WAIT <reason> retry=<s>` logs `coor wrap: preflight WAIT <reason>:
   next try in <wait> s` to `<home>/wrap/monitor.log` and stderr, sleeps for
   the clamped retry window (1 to 3600 s, default 300 s) and tries again. The
   monitor cursor stays untouched until preflight returns `READY`.
3. **Review-only notice matching the loop.** When startup preflight returns
   `READY review-only`, `coor wrap` logs the state and delivers the fixed
   notice `[coor wrap] Preflight level: review-only. With review-only, take no
   new issue.` ahead of tasks (via `Kind::Preflight` in channel mode or
   `Deliverer::notice` in typed mode). When a task-time check transitions into
   `review-only` (from `full` or after a `WAIT`), the notice goes once before
   the waiting task. When a later check gives `READY full`, a second fixed
   line says that the limit ended; else the agent keeps the instruction for
   the rest of the session. Channel events have their own kind, because the
   model reads `kind="notice"` as the end of the monitor. A typed level line
   that gets no Enter (the user cleared it, or a write failed) goes back to
   the front of the queue. No task goes before it, so the tool can get the
   line two times, but never a task without it.
4. **Non-blocking per-task gate (`wrap::preflight::Gate`).** While the wrapped
   program runs, both typed (`pty.rs`) and channel (`channel/route.rs`)
   delivery run `coor preflight` on a background thread when a task (`Direct`
   or `Nudge`) waits to be handed to the tool. Fixed `Notice` lines (such as
   an ended monitor or the `review-only` notice itself) are not held. On
   `WAIT`, tasks stay queued until the retry time expires and the next check
   returns `READY`. If a `Direct` message ages past 15 minutes while waiting,
   the existing age check turns it into a nudge. A `READY` permits the one
   task that it was run for, for at most 60 s. A nudge that waits for its gap
   runs no check, so it leaves no `READY` that a later direct message can use.
   A task that gives no event (a nudge with `nudge = false`) runs no check.
   The gates of the two deliveries share the level that was told and the
   retry time, so a change to the typed delivery does not ask again early.
   A stop order is not a task and does not wait for the gate. Else a `pause`
   would hold its own nudge until the `resume`. `classify::is_stop` is the
   one place of this rule for the two deliveries:
   - A typed `hold`, `stop`, `freeze` or `pause` to the agent, to one of its
     groups or to `all`, with any argument. The broker pauses an agent by its
     id, its display name or `all` (protocol.md, section 25), and `coor wrap`
     does not know the display name. Thus a command that names a different
     agent also counts. It gives only the fixed nudge, which starts no task.
   - A direct text message that starts with `HOLD`, `STOP` or `FREEZE`, by
     the rule of `status::signal`.

   A stop order goes before the tasks that the gate holds. Each held direct
   message that is older than the stop order then becomes a nudge: an old
   `GO` after a newer `HOLD` would undo the hold. The agent reads the two in
   the log, in their order. A newer direct message stays a direct message.

   With `nudge = false` no nudge can replace a held message, so it would be
   lost. There, the held message stays a direct message:
   - A stop order with a text line (`DIRECT HOLD`): the older held messages
     go to the tool first, and the stop order goes last. They do not wait for
     the gate. This is the order from before the gate.
   - A stop order that gives the tool no line (a typed command, or a text of
     a sender that is not in `direct_from`) changes nothing. The held
     messages wait for the gate. A `pause` that the broker applies to
     this agent keeps the gate closed until the `resume`. A `pause` of a
     different agent has no effect here. To give the held messages at once
     was dropped: a `pause` would then start the work that it must stop.
     Limit: a typed `hold`, `stop` or `freeze` does not close the gate, and
     the tool does not know about it. An older message can go to the tool
     after such a command.

   The age rule (15 minutes) and the limit of 50 waiting messages
   ([446](446-coor-wrap.md)) do not change. With `nudge = false`, a message
   that exceeds one of them gives no line. It is in the log.

   One run can last 90 s more than the `timeout` of the usage command.
5. **No profile and review-only: hold the start.** coor types nothing into a
   tool with no profile (`codex`, `agy` and `grok` have none built in), so
   the session would start with no limit. coor holds the start as for `WAIT`,
   and the log line names the two ways out: a `[wrap.tool.<name>]` profile or
   `preflight = false`.
6. **Diagnostics.** The token check reads the whole stderr text before the
   line is cut to 300 characters. When bytes are missing (over 64 KiB, or a
   failed read), the text is not shown: a cut token has no form to find.

## Dropped

- Giving a tool with no profile the limit as a start argument (for example a
  configuration option of codex): it can replace a setting of the user, and
  no such option was tested on the build machine.
- Running preflight inside the `coor wrap` PTY loop thread synchronously: a
  slow `claude -p /usage` check (up to 30 s) would freeze key passthrough,
  window resizes and screen reads.
- Failing on non-builtin tool names (such as `coor wrap -- sh`): kept skipped
  so wrapper scripts without `--tool` keep working.
- Polling `coor preflight` on a fixed timer while no task waits: checking at
  start and as each task is handed avoids idle subprocesses and matches #541.
