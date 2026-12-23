# 595: A signal to a session process that is gone is no test failure

Issue: #595. Agent: rock-tbacon.

**Status**: proposed

## Cause

`a_hold_during_a_session_names_the_leases_that_the_session_end_released` sends
SIGTERM to the tool process and then to the process that the tool started. It
asserted that each `kill` succeeds. When the tool ends, the second process can
end before its `kill` runs. `kill` then gives an error for a process that is
gone. The test needs only the end of the session, so this error says nothing
about `coor`.

## Chosen

The test helper `term_session_pid` accepts a failed `kill` only when the
process does not run. A failed `kill` on a live process still fails the test,
with the text of `kill`. The checks of the released lease, the pause and the
status text do not change.

## Why

The end of the session is the condition of the test. It is reached when the
process got the signal or when it was already gone.

## Dropped

- **Ignore each result of `kill`.** A signal that a live process did not get
  then shows only as a timeout of the log, 10 s later and with no cause.
- **Send the signal to the second process first.** The tool waits for that
  process, so the tool then ends by itself. The same race stays, on the other
  process.
- **Send one signal only.** The test then depends on how the loop ends the
  rest of a session. Other tests cover that.

## Effect on users

None. Only test code changes. No CHANGELOG entry.
