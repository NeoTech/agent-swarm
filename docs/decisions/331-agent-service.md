# 331: coor agent service

Issue: NeoTech/agent-swarm#331 (part 3 of #328). Decided by the issue worker
`coor331-mkinney`. The maintainer accepted the scope of #328. The behaviour
follows the units and plists that the fleet of the account `mkinney` writes
today, and the section "For #331" of `docs/decisions/330-agent-run.md`.

## Chosen

- **Actions `install`, `check`, `remove`.** The issue names `install`,
  `uninstall` and `status`; the task of this run names `install`, `check` and
  `remove`. Both sets work: `status` is a name for `check`, `uninstall` a
  name for `remove`. `check` follows `coor agent init --check`: it writes
  nothing, prints one `drift:` line for each difference and exits 1 on a
  difference. `--all` takes each agent folder with an `agent.env`; `remove
  --all` also takes each installed coor agent unit whose folder is gone.
- **One unit file for each agent, not a template unit.** systemd:
  `coor-agent-<name>.service`, not `coor-agent@.service` of the issue. Each
  unit holds the real paths of its agent (the agents folder, the agent
  folder, the log), so `--agents-dir` works for each agent, and `remove`
  of one agent never changes the unit of a different agent. launchd needs
  one plist for each agent anyway (label `coor.agent.<name>`).
- **The text from a template in the code, with real paths.** `ExecStart`
  and `ProgramArguments` hold the coor program that ran `install`,
  `agent run <name>` and `--agents-dir <real path>`. The agent folders are
  real paths (#329). The coor program is the `coor` on PATH when it is the
  same file as the running program (a package link such as
  `/opt/homebrew/bin/coor` stays valid after an upgrade, review 5), else the
  real path of the running program. A new coor path shows as drift in
  `check`; `install` writes it again.
- **systemd stop and restart.** `KillMode=control-group` is written
  explicitly (it is the default; never `process` or `none`), with
  `KillSignal=SIGTERM` and `TimeoutStopSec=30` (the loop needs up to 10 s to
  end the session group). `Restart=on-failure`, `RestartSec=30`,
  `RestartPreventExitStatus=2` and `StartLimitIntervalSec=0`: the loop exits
  0 on SIGTERM and 2 on a refusal at the start (#330), so a refusal does
  not restart, and a crash restarts without a limit.
- **launchd stop and restart.** `AbandonProcessGroup` is written as false
  (the default), so a stop ends the whole process group. `KeepAlive` with
  `SuccessfulExit` false, `ThrottleInterval` 30 and `ExitTimeOut` 30.
  launchd cannot skip one exit code: a refusal (exit 2) starts again each
  30 s. The reason is in `service.log` and `loop.log` each time. The #330
  watchdog covers a crash of the loop; the manager covers a kill of the
  watchdog.
- **A fixed PATH.** The folder of coor, the folder of the tool (found on the
  PATH of the shell that runs `install`), `~/.local/bin`, `~/.cargo/bin`,
  `~/bin`, then the system folders (macOS: also `/opt/homebrew/bin`). The
  loop needs `/bin/sh` and `kill` (#330); both are in the system folders.
  The PATH of the shell is not copied. `install` refuses (exit 2, nothing
  written, the running service stays) when the tool is not on the PATH of
  the shell (review 2): a unit without the tool folder fails at each start.
  `check` from such a shell prints a warning and reports the PATH line as
  drift.
- **No token.** The unit holds no token and no `COOR_*` value. The loop
  takes `COOR_HOME` of the agent folder and reads its credentials (#330).
  A test installs an agent whose credentials file has a known token and
  reads each written file and each manager call for it.
- **Logs in the agent folder.** stdout and stderr go to `service.log`
  (systemd `append:`, launchd `StandardOutPath` and `StandardErrorPath`).
- **Idempotent install.** The file is written (new file, then a rename)
  only when its text differs. `daemon-reload` runs only after a write.
  `enable` and `start` run only when the service is not enabled or does not
  run. A new text restarts a running service (systemd `restart`; launchd
  `bootout`, then `bootstrap`), because `install` must make the new text
  take effect. The report says that the running session ends.
- **A mark for an install that did not end (review of #339).** Before it
  writes a new text, `install` writes `.<unit file>.coor-pending` next to the
  unit, and deletes it when the manager calls end. While the mark is there,
  `check` reports drift and `install` handles the text as new (reload and
  restart; launchd unload and load). One rule covers both managers. Dropped:
  `NeedDaemonReload` of systemd (it does not see a failed restart, and
  launchd has no equal).
- **Linger is a note.** `install` and `check` print a note when
  `loginctl show-user <uid> --property=Linger` is not `yes`. coor does not
  run `enable-linger`: it can need an administrator, and it changes the
  host, not the agent. A note is not drift.
- **Refusals.** Windows: the `coor agent` refusal (exit 2). A different OS,
  `systemctl --user` with no user manager, a systemd older than 240 (no
  `StandardOutput=append:`, review 3), or a Mac with no `gui/<uid>` domain:
  exit 3 with the reason, before any write. systemd reads `%`, `$`,
  `\`, quotes, spaces and `;` in a unit line; a path with one of them is
  refused, not quoted. launchd escapes XML and refuses a control character.
- **`--all` goes on past a broken agent (review 1).** Each failure is one
  `error: agent <name>:` line; the exit is 1 at the end. With one name the
  error is the answer. `check --all` also reports a unit whose agent folder
  is gone (review 8).
- **systemd states (review 6).** `activating` (also the wait before a
  restart) and `reloading` count as present: `install` starts nothing then,
  so it does not cut the restart wait short. `check` still reports them as
  "does not run". Only `enabled` counts as enabled: our unit is always in
  the user unit folder, and `enable` of an `enabled-runtime` unit makes it
  last after a reboot, which is the aim of `install`.
- **remove (review 7).** `disable --now` when systemd knows the unit file;
  `stop` alone when the file is gone and the unit still runs; then
  `reset-failed`.
- **launchd unload (review 4).** `bootout` can answer error 36 while the
  job stops, so coor waits for the state, not the exit code: up to the
  stop time of the plist and 10 s. A job that does not go is a clean error
  with the launchd answer.
- **No `network-online.target` (review 10).** A user manager does not have
  it. The monitor of the loop retries the broker by itself (#330).
- **No new dependency.** The managers are called as programs
  (`systemctl`, `loginctl`, `launchctl`, `id`) through a small `Runner`
  trait. The tests replace it with a fake manager.

## Dropped

- **Stop at an idle point in `remove`** (the STOP state of the issue). The
  loop has no answer that says "idle now", so `remove` would have to guess
  a wait. `remove` stops the service as `systemctl stop` does: the loop ends
  the session and its processes and releases the leases (#330). To wait for
  an idle point, write `STOP` first and watch `loop.log`.
- **`coor status` of the agent in `check`.** It needs the broker; `check`
  reports only the files and the manager. Run `coor status` with the
  `COOR_HOME` of the agent folder.
- **A template unit (`coor-agent@.service`).** See above.
- **`loginctl enable-linger` by coor.** See above.
- **A real systemd or launchd run in the tests.** CI has no user manager,
  and a test must not change the services of the developer. The tests
  check the text (and `plutil -lint` on macOS) and the manager calls with a
  fake.
