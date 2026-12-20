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
   new issue.` ahead of tasks (via `Kind::Notice` in channel mode or
   `Deliverer::notice` in typed mode). When a task-time check transitions into
   `review-only` (from `full` or after a `WAIT`), the notice goes once before
   the waiting task.
4. **Non-blocking per-task gate (`wrap::preflight::Gate`).** While the wrapped
   program runs, both typed (`pty.rs`) and channel (`channel/route.rs`)
   delivery run `coor preflight` on a background thread when a task (`Direct`
   or `Nudge`) waits to be handed to the tool. Fixed `Notice` lines (such as
   an ended monitor or the `review-only` notice itself) are not held. On
   `WAIT`, tasks stay queued until the retry time expires and the next check
   returns `READY`. If a `Direct` message ages past 15 minutes while waiting,
   the existing age check turns it into a nudge.

## Dropped

- Running preflight inside the `coor wrap` PTY loop thread synchronously: a
  slow `claude -p /usage` check (up to 30 s) would freeze key passthrough,
  window resizes and screen reads.
- Failing on non-builtin tool names (such as `coor wrap -- sh`): kept skipped
  so wrapper scripts without `--tool` keep working.
- Polling `coor preflight` on a fixed timer while no task waits: checking at
  start and as each task is handed avoids idle subprocesses and matches #541.
