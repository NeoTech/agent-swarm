# 255: where the tests of the `onboard` revoke are

Status: proposed.

## Chosen

- The tests of `onboard` are in `cli/src/join/tests/revoke.rs`, a child of
  the `join` tests. Issue #255 names `cli/src/join/tests.rs`. That file has
  355 lines, and more tests would pass the limit of 400 lines.
- The tests cover each exit of `onboard` after the sign-in: the three
  refusals before the token is stored, and the success, the failed skill
  install and the failed check after it.
- A test of a stored token uses a loopback listener and refuses a queued
  connection. A closed port is not sufficient: a failed revoke only writes
  to stderr, so the test would pass.

## Dropped

- A change to `cli/src/join.rs`. The tests found no defect.
