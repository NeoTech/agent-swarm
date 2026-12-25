# 664: A coor process of a test ends with the test

Issue: #664. Agent: uma-tbacon.

**Status**: proposed

## Cause

A test starts `coor` as a child process. A Rust `Child` does not kill its
process when it goes out of scope, and no code of the test runs after a
`SIGKILL`. Thus these processes stayed:

- `coor agent run bot` and `coor agent run bot --rounds 1`, after a failed
  check or a stopped test run. `Agent::spawn` starts them, and each test of
  `cli/tests/agent_run*.rs` and `agent_start.rs` that uses it could leave one.
- `coor monitor`, after a stop of a test of `monitor*.rs` or
  `multi_monitor.rs`, or of a Worker test with the real CLI.

These programs run until they are stopped, so they stay for hours. A command
that ends by itself does not stay.

## Chosen

- **Linux, each stop:** `coor_command` asks for the parent-death signal
  (`prctl(PR_SET_PDEATHSIG)`). The system kills the child when the thread of
  the test ends: after a return, a panic or a `SIGKILL` of the test process.
- **The signal is `SIGKILL`.** The loop only stores a `SIGTERM`. A loop that is
  blocked in a read does not see it. The watchdog of the loop ends the session
  after a kill of the loop.
- **Each system, a panic:** the guard `Started` kills and reaps the child in its
  `Drop`. The loops, the monitors, the wraps and the channel servers of the
  tests have it.
- **The Worker suite:** `spawnTied` starts the programs that run until they are
  stopped through `setpriv --pdeathsig KILL` on Linux.
- **The report:** `cargo test` runs `zz_left_processes` last, and npm runs
  `posttest` after `npm test`. Each one names the `coor` processes of this build
  that have no parent, and fails.

## Why

One hook in `coor_command` covers each test that uses it, also a new one. A
process with a parent is not in the report, so a second suite in a different
terminal does not make it fail.

## Dropped

- **A process group that the harness ends.** After a `SIGKILL` of the harness
  nothing ends the group, and a session of the loop has its own group.
- **`SIGTERM` as the signal.** See above.
- **A new dependency for child processes.** `libc` is there already.

## Limits

- On macOS a `SIGKILL` of the test process can still leave a child: the system
  has no parent-death signal. The report of the next full run names it.
- The two reports run only when the tests before them pass. After a failed run,
  the next green run gives the report.

## Effect on users

None. Only test code changes. No CHANGELOG entry.
