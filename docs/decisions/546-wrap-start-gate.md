# 546: the monitor of `coor wrap` holds its message lines until the tool runs

- **Status**: proposed
- **Chosen**: a start gate in `cli/src/wrap/feed.rs`. `feed::start` gives
  an `Opener` to `coor wrap`. The message sink of the monitor waits for the
  gate before it logs a line. `pty::run` opens the gate after the program
  spawn, when the reader and the writer of the terminal are also open: no
  start step that can fail comes after the gate. Each start step that fails before that point drops the opener and
  closes the gate. Then the next message line is a write error, so the
  monitor ends before `cursor.advance` (the rule of `deliver` in
  `cli/src/monitor.rs`). The diagnostic lines of the monitor do not wait.
  The monitor also flushes its output before each cursor move that has no
  message line before it: the jump over a long backlog, the first position of
  a folder with no cursor, and a message that is not for the agent. The flush
  of the sink waits for the gate, so these moves also wait.
- **Why**: the monitor must start first. Its start proves that no other
  monitor holds the cursor, and only then may the start change the Codex
  rule folder (#522). Thus the steps cannot all move before the monitor.
  The gate covers each failing step after the monitor start with one
  mechanism: the commit of the deny rules, `channel::session::start` and
  the program spawn. A line that waits is not in the log yet, so the next
  start logs it one time.
- **Dropped**:
  - A pre-check that the rules folder is writable before the monitor start.
    It covers only the commit, not the channel session or the spawn, and the
    folder can change between the check and the commit.
  - A monitor option that does not save the cursor until a signal. It
    changes `coor monitor` itself for one caller, and the cursor rule of
    docs/protocol.md section 8 is shared by each monitor.
