# 328: coor agent soak and the move of a fleet kit

Issue: NeoTech/agent-swarm#328. Decided by the issue worker `finwork328-1`.
The maintainer accepted the scope of #328
([comment](https://github.com/NeoTech/agent-swarm/issues/328#issuecomment-7446668816)).
The three parts (#329, #330, #331) are merged and closed. The issue stays
open for two items: the move of the fleet that the issue names to
`coor agent`, and the done-means "one Codex agent and one Claude agent run
on `coor agent` for 24 hours without a manual step"
([check of 2026-12-06](https://github.com/NeoTech/agent-swarm/issues/328#issuecomment-7463241583)).
Both are operations on hosts of the fleet. This record is about the code
that makes them repeatable and the result visible.

## Chosen

- **A read-only check, `coor agent soak <name>`.** "Without a manual step"
  must be a result that a person can repeat and paste, not a feeling. The
  loop already writes each fact that is needed: `start:` and `end` lines,
  `self-stop:` and `pause:` lines in `loop.log`, and one line for each
  session in `runs/sessions.tsv`. `soak` reads these files and gives `PASS`
  or `FAIL` with each reason. It writes nothing and does not use the
  network, so it is safe on a running agent.
- **The rules.** A signal end (`SIGTERM`, `SIGHUP`, `SIGINT`) or a plain
  `end` (`--rounds`) in the window is a stop from outside: a person, a
  reboot or a new `service install`. A self-stop or a pause needs a person or
  a message. These fail. An error end followed by a `start`, and a `start`
  with no end before it (a crash or SIGKILL), are restarts by the service
  manager: they pass. The loop must be running and not paused at the start
  of the window, and at least one session must start in the window.
- **The error end line has the exit code (review of this change).** The
  systemd unit has `RestartPreventExitStatus=2`, and a usage or config error
  (also `the monitor of the agent ended`) exits 2. So a `start` after such an
  end can be a person. `coor agent run` now writes `end: exit <code>:
  <error>` (`soak::error_end`), and `soak` fails on exit 2 and on an error
  end with no code (a line of an older coor). launchd restarts exit 2, so
  this is a false FAIL on macOS, on the safe side.
- **Known limits, in the docs.** A power loss writes no end line, so the
  next `start` in 30 min passes as a crash restart. A manual `coor agent
  run` in 30 min after a crash also passes as a restart by the service. A
  `soak` in the 30 s before a service restart gives `did not start again`.
- **Fail closed on a pause.** The check cannot tell a HOLD of a person from
  a HOLD of a coordinator agent. A false FAIL costs one look at the reason;
  a false PASS would close the issue on wrong evidence.
- **A silence of more than 30 min fails (review of PR #402).** A loop that
  gets SIGKILL and is not started again (the systemd start limit) writes no
  end line. Without a limit, `soak` gave `PASS` for it. Now the loop writes
  an `alive` line to `loop.log` when it wrote no line for 10 min
  (`Log::beat_at` in the monitor pump, which runs in each wait, preflight and
  session). So a preflight `WAIT` of hours on a healthy agent still has a
  record each 10 min, and a gap of more than three beats (30 min) means that
  the loop was not running. A log of an older coor has no `alive` line and
  fails (fail closed).
- **A beat after each monitor event (finish of #328).** The pump took all
  waiting events first and wrote the beat only after them. A stream of
  events with no pause and no log line (for example `ack` lines) for more
  than 30 min then gave a false FAIL. `Drain::drain` in `listen.rs` now
  checks the beat after each event too. The check is one read of the clock
  and one compare, so its cost is small. One drain takes at most
  `DRAIN_MAX` events (`cli/src/agent/listen.rs`), then returns to its caller.
  `Loop::wait` sleeps 100 ms between two pumps, so this also limits the rate;
  the monitor channel is a rendezvous channel, so the monitor waits and no
  event is lost. With a beat after each event,
  a stream with no pause must not keep the loop from its wait, preflight
  and session checks. Dropped: a beat thread of its own, because a thread
  that writes `alive` while the loop is stuck would hide a stuck loop from
  `soak`.
- **One check for the pair of the done-means (finish of #328).** The
  done-means names two agents with two tools. A `PASS` of two separate
  checks does not show the tools, and a person must compare them by hand.
  `soak` now takes several names and `--need-tool <tool>`. The summary needs
  each agent to pass and, for each needed tool, one passing agent that used
  only that tool in all sessions of the window (the tool field of
  `runs/sessions.tsv`, which `round.rs` writes from the tool profile). An
  agent with two tools counts for none, so one agent cannot stand in for
  both. The tool comes from the sessions, not from `TOOL=` in `agent.env`,
  because the sessions show what ran; a changed `agent.env` shows only what
  will run. All folders are read before the first report, so a missing folder
  is exit 2 and not a half report. One name with no `--need-tool` keeps the
  old output, so a script that reads it does not break.
- **Default window 24 h, at most 720 h.** 24 h is the window of the issue.
- **Platform-neutral code.** The check only reads files, so it builds on
  Windows too (the CI matrix). It does not refuse on Windows, because a log
  copied from a Linux host can be checked there. The help of `coor agent`
  and the Windows section of `docs/agent.md` say so.
- **The move of a kit is a doc section.** The steps are in `docs/agent.md`
  ("Move a fleet kit to coor agent"). The kit of the fleet is not in this
  repository, so the steps name the settings of `agent.env` and the skill
  prompt, not the old files.

## Dropped

- **The longest silence as information only** (the first form of this
  change). It gave a false `PASS` for a loop that stayed dead.
- **A limit from the sleep and timeout values of `agent.env`.** The values
  can change during the window; a fixed beat is simpler and does not depend
  on them.
- **A broker query (`coor who`, the status of the agent).** The status shows
  the state now, not the 24 hours before. The local files have the history,
  and the check stays offline.
- **Reading `service.log` of the service manager.** Its text belongs to
  systemd or launchd and differs by host. `loop.log` has each start and end.
- **A fixed `--done-means` flag** that holds the two tool names. The general
  `--need-tool` costs one more word on the command line and also serves a
  fleet with other tools (grok, agy).
- **Closing #328 from code.** The 24-hour runs happen on the hosts of the
  fleet, with real logins and tokens. Only a person with those hosts can
  run them and post the `soak` result.
