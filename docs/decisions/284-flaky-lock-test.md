# 284: Unlock the update-order lock before the file closes

Issue: #284. Agent: coor284-mkinney.

## Cause

`take_lock` (cli/src/update_order.rs) locks `<state>.lock` with
`File::try_lock`. On Unix this is `flock`. An `flock` lock belongs to the open
file description, not to the descriptor or the process.

Rust opens each file with `O_CLOEXEC`. A child process that a different thread
starts gets a copy of the descriptor table at the fork. The copy closes at the
exec, not before. In that short time the child shares the open file
description. When the run drops its `File` in that time, the close does not
free the lock: the child still holds a reference. The next `try_lock` then
gets `WouldBlock`.

In `cargo test`, the `join` tests start the test binary again as a child
process, in parallel with the lock test. This caused the failure at
`cli/src/update_order_tests.rs:181` ("the lock is free after the run").
Before the fix, 1 of 50 full library runs failed. The new stress test
failed in 20 of 20 runs.

## Chosen

A guard `UpdateLock` holds the file. Its `Drop` calls `File::unlock` before
the file closes. `flock(LOCK_UN)` frees the lock for every reference to the
open file description, so a child process in its fork-to-exec time cannot
keep it. On Windows, `unlock` is `UnlockFile`. The result is the same there.
An unlock error is logged and does not stop the run.

The pinning test `the_lock_is_free_after_the_run_while_other_threads_start_processes`
starts child processes on 4 threads and takes and frees the lock 2000 times.

## Dropped

- **Change only the test (retry or serial run).** This hides the cause. The
  lock code then stays wrong in each process that starts children on a
  different thread.
- **POSIX record locks (`fcntl F_SETLK`).** A fork does not copy them, but
  they belong to the process. Two runs in one process are then not refused,
  and a close of any descriptor of the file frees them.
- **A global mutex around each process start.** Every spawn in the CLI would
  have to know about it. Too wide for this fix.

## Effect on users

None that a user sees. `coor update-order` is one run in one process, and the
thread that holds the lock does not start a child process at the time of the
drop. No CHANGELOG entry.
