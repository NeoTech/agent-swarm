# 676: coor agent on Windows

Issue: NeoTech/agent-swarm#676. Decided by the issue worker `tank-tnancy`.
This changes the Windows refusals of `329-agent-init.md`,
`331-agent-service.md` and `497-agent-new.md`, and the line about Windows in
`265-preflight.md`.

## Chosen

- **One loop for each system.** The loop, its files and its log lines are the
  same code. Only small modules differ: the stop signals and the process
  group (`signals_windows.rs`), the parent process (`parent_windows.rs`), the
  host values of preflight and the service text.
- **A Job Object for each session.** The job has the flag "kill on close".
  Each child process of the tool is in the job, also one that loses its
  parent. A stop ends the job at once: Windows has no SIGTERM that each
  program reads, so there is no time for a soft end.
- **A parent process for `coor agent run`.** It starts the loop as a child in
  a job and starts it again when the loop asks for a new coor build. On Unix
  the loop replaces its own process (`exec`), and Windows has no such call. A
  kill of the parent ends the loop and the session.
- **A stop request is a file.** `coor agent service` writes `loop.end` in the
  agent folder, and the loop looks for it. A task has no console that gets a
  Ctrl-Break from a different process. The loop then ends in the normal way
  and releases its leases. Only a loop that does not answer is ended hard.
- **The Task Scheduler for the service.** A task of the user needs no
  administrator and no password (`InteractiveToken`, `LeastPrivilege`).
- **A trigger that repeats each minute.** A login trigger needs an
  administrator. The repeated trigger starts the loop after a login and after
  a crash, and `IgnoreNew` prevents a second loop. The lock of the agent
  folder is the second guard.
- **"Running" is the lock of the loop.** The state words of `schtasks` are in
  the language of the system. coor reads only exit codes and XML tags.
- **The task file is ASCII XML.** Each other character is a numeric
  reference, so the code page of the system does not matter. `%` and `$(` in
  a path are refused, because the Task Scheduler replaces them.
- **Log and PATH as arguments.** A task has no field for them. The hidden
  options `--service-log` and `--service-path` of `coor agent run` hold them.
- **`.cmd` and `.bat` tools are refused.** They run through `cmd.exe`, which
  cannot take a prompt with more than one line in a safe way.
- **Preflight measures memory and disk.** `GlobalMemoryStatusEx` and
  `GetDiskFreeSpaceExW` give them. Windows has no load average, and its page
  file is not the same as swap: both stay "not measured", and the documents
  say so.
- **No new dependency.** Six more features of `windows-sys` 0.52, which the
  crate already uses.

## Limits

- The Task Scheduler cannot skip an exit code. A loop that ends with exit 0
  or 2 starts again after a minute.
- The task runs only while the user is logged in. A logoff can end the loop
  before it releases its leases. The leases then expire.

## Dropped

- **A Windows service.** Its install needs an administrator, and it runs in a
  session without the login of the tool.
- **`coor wrap` on Windows.** The issue puts it out of scope.
- **A load value from the CPU use.** It is not the same measure as the load
  average, so the default limit would be wrong.
