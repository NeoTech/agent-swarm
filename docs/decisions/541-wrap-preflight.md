# 541: run `coor preflight` in `coor wrap`

Status: taken by an agent for issue #541. The maintainer can change any
item. [579-wrap-preflight-cases.md](579-wrap-preflight-cases.md) changes some
details.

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
   monitor cursor stays untouched until preflight returns `READY`. The start
   is never silent: a line before the first check says that preflight runs,
   and the first `WAIT` also gives the ways out (Ctrl-C, `coor preflight
   --tool <tool>` for the checks, `preflight = false`). A broker with no
   preflight route does not hold the start: the local result counts. A broker
   that does not answer in 30 s is `WAIT broker unreachable retry=60`, as in
   `coor preflight`: the start waits, with one line for each try, until the
   broker answers. A usage that coor cannot read holds the start in the same
   way. Examples are a broken session file and old data (#506). The one
   exception is item 7.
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

   With `nudge = false` the delivery gate does not apply: each direct message
   goes to the tool at once, in the order of its `seq`, the same as before
   #541. The preflight at the start stays; no later check runs, so a
   review-only line of the start stays valid for the whole session.

   One run can last 90 s more than the `timeout` of the usage command.
5. **No profile and review-only: hold the start.** coor types nothing into a
   tool with no profile (`codex`, `agy` and `grok` have none built in), so
   the session would start with no limit. coor holds the start as for `WAIT`,
   and the log line names the two ways out: a `[wrap.tool.<name>]` profile or
   `preflight = false`.
6. **Diagnostics.** The token check reads the whole stderr text before the
   line is cut to 300 characters. When bytes are missing (over 64 KiB, or a
   failed read), the text is not shown: a cut token has no form to find.
7. **No session file yet: the start goes on.** A Codex folder with no session
   file cannot get one before the tool runs. Thus `usage unknown: no codex
   session file` must not hold the start
   ([decision 2 of the coordinator](https://github.com/NeoTech/agent-swarm/pull/557#issuecomment-7954884022)).
   - **The start.** One line in the log and on stderr says that the usage is
     not known yet, because the tool has not run in this folder. The usage
     check then counts as `full`. Each other check stays: a different `WAIT`
     holds the start, and a different review-only gives review-only.
   - **The check before each task.** While no session file exists, it has the
     same rule: the task goes to the tool, with the same line in the log.
     Else the first task waits for a file that only a task can make. From the
     first session file on, the normal rule applies.
   - **Only this case.** The session folder does not exist, or coor read all
     of it and found no session file. A folder that coor cannot read, a link
     in it, a session file in an unknown place, a file with no usage, a
     broken file and old data keep the `WAIT`.
   - **A typed reason.** The usage check marks the case with
     `Unknown::NoSessionYet`. `coor wrap` gives `coor preflight` the option
     `--allow-no-session`, and only then the check passes and the line `USAGE
     no-session-yet` comes before the result line. No code compares the text
     of a reason. `coor preflight` without the option does not change. The
     check passes in `coor preflight`, not in `coor wrap`: thus the broker
     gets the `READY`, and its pause or hold still applies.
   - `unknown_action = "review-only"` is a setting of the user, so it stays:
     the level is then review-only, and item 5 applies.
   - **Not changed.** A session that ends before its first turn can leave a
     session file with no usage. That is not this case: the next start waits.
     If Codex writes such a file at its start, the first task of coor also
     waits until the user starts a turn. This was not tested with a real
     Codex.
     `coor agent run` had the same dead end with a new Codex folder. #579
     removed it.

## Dropped

- To compare the reason text of the `WAIT` in `coor wrap`: a change of the
  text would hold the start again, and a broker can send any reason.
- A gate with `nudge = false`: no nudge can replace a held message there. Thus
  a stop order lost the held messages, or it released them before their check.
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
