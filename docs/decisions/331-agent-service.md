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
  and `ProgramArguments` hold the real path of the coor program that ran
  `install` (`current_exe`, then the real path), `agent run <name>` and
  `--agents-dir <real path>`. A new coor path shows as drift in `check`;
  `install` writes it again.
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
  The PATH of the shell is not copied, so the text does not change with the
  shell, and `check` gives the same answer from each shell.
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
- **Linger is a note.** `install` and `check` print a note when
  `loginctl show-user <uid> --property=Linger` is not `yes`. coor does not
  run `enable-linger`: it can need an administrator, and it changes the
  host, not the agent. A note is not drift.
- **Refusals.** Windows: the `coor agent` refusal (exit 2). A different OS,
  `systemctl --user` with no user manager, or a Mac with no `gui/<uid>`
  domain: exit 3 with the reason, before any write. systemd reads `%`, `$`,
  `\`, quotes, spaces and `;` in a unit line; a path with one of them is
  refused, not quoted. launchd escapes XML and refuses a control character.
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
