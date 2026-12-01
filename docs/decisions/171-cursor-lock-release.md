# 171: The cursor releases its lock explicitly

- **Status**: proposed.
- **Chosen**: the cursor lock is a small type, `Lock`. Its `Drop` calls
  `File::unlock` before the file closes.
- **Why**: a process that another thread starts gets a copy of each open
  descriptor until its exec closes them (`O_CLOEXEC`). The copy points to the
  same open file, so it holds the same `flock` lock. A close of the cursor
  file alone does not release the lock while the copy is open. The next
  `Cursor::open` then gets `WouldBlock`. This is the root cause of the
  flaky `write_then_read_after_a_restart` test (about 1 run in 20 on M5).
  The same race can refuse a monitor that restarts in a process that also
  starts child processes. An unlock acts on the open file, so it also
  releases the lock of the copy. The test
  `a_copy_of_the_lock_descriptor_does_not_keep_the_lock_after_the_cursor_ends`
  makes the copy with `try_clone` and fails without the fix on each run.
- **Dropped**:
  - Serialize the tests, or give each test its own folder: the folders are
    already separate. This hides the race in tests and leaves it in the
    product.
  - A retry loop in `Cursor::open`: it waits for a time that nobody can
    bound, and it can hide a real second monitor.
