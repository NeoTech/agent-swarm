# 328: coor agent soak and the move of a fleet kit

Issue: NeoTech/agent-swarm#328. Decided by the issue worker `finwork328-1`.
The maintainer accepted the scope of #328
([comment](https://github.com/NeoTech/agent-swarm/issues/328#issuecomment-7446668816)).
The three parts (#329, #330, #331) are merged and closed. The issue stays
open for two items: the move of the fleet of the account `mkinney` to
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
  next `start` passes as a crash restart. A `soak` in the 30 s before a
  service restart gives `did not start again`.
- **Fail closed on a pause.** The check cannot tell a HOLD of a person from
  a HOLD of a coordinator agent. A false FAIL costs one look at the reason;
  a false PASS would close the issue on wrong evidence.
- **The longest silence is information only.** A preflight `WAIT` until a
  usage reset can last hours on a healthy agent, so a limit would be a guess.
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

- **A gap limit between log records.** See the longest silence above.
- **A broker query (`coor who`, the status of the agent).** The status shows
  the state now, not the 24 hours before. The local files have the history,
  and the check stays offline.
- **Reading `service.log` of the service manager.** Its text belongs to
  systemd or launchd and differs by host. `loop.log` has each start and end.
- **Closing #328 from code.** The 24-hour runs happen on the hosts of the
  fleet, with real logins and tokens. Only a person with those hosts can
  run them and post the `soak` result.
