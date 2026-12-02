# 196: Each test settings folder has a random name

- **Status**: proposed.
- **Chosen**: the test helpers `common::unique()` (used by `Broker::home`)
  and `common::install::temp_dir` add 8 random bytes to the process id and
  the counter. They make the folder with `create_dir`, not
  `create_dir_all`, so a test never uses a folder that exists.
- **Why**: the mock broker does not drop connections. The text
  `connection failed: io: Peer disconnected` is the expected stderr of the
  outbox test step that drops 3 POSTs on purpose. The real cause is in the
  test folders. The name `coor-test-<pid>-<counter>` comes again when the
  system uses a process id again. Tests do not remove their folder when they
  fail, and many tests do not remove it at all. On M5 the temp folder held
  19,047 `coor-test-*` folders, 2,820 of them with an `outbox`, and 229 with
  a read-only `credentials` file. A test binary that gets an old process id
  then finds old outbox entries (all outbox tests of that binary fail
  together, as in the #195 review) or a read-only `credentials` file
  (`Permission denied`, seen in the `next` suite during the baseline runs).
  The `install` fixture had the same name rule; its `remove_dir_all` result
  was ignored, so an old folder could stay.
- **Dropped**:
  - Remove each folder at the end of each test (a guard with `Drop`): a
    large change to many tests, and a failed test must keep its folder for
    the person who reads the failure.
  - A change in the mock broker (backlog, keep-alive, early close): the
    broker was not the cause.
  - A clean-up of the old folders in the temp folder: it is not necessary
    with random names. A person can remove `$TMPDIR/coor-test-*` by hand.
