# Issue 662 decision record

Status is proposed - waits for the maintainer.

- The failure comes from the test, not from the CLI. The test took a free port
  from the system, closed it and expected that it stays closed. The system can
  give the same port to a test file that runs at the same time.
- `closedPort()` in `worker/test/support/closed_port.mjs` picks a port from
  20000 to 29999. This is below the range from which Linux, macOS and Windows
  give a free port, so `listen(0)` in a different test never gets it.
- The port is random in that range and is opened one time before use. A port
  that a server has is not picked. Two test runs on one computer can still pick
  the same port, but this is rare (1 in 10,000 for each pair).
- Drop one fixed port: two agents that test on one computer would always
  collide.
- Drop a second attempt after a wrong answer: it would hide a wrong reason that
  the CLI gives.
- Some Rust tests of the CLI also close a port from the system and expect that
  it stays closed (for example three tests in `cli/src/model_check_tests.rs`).
  No failure of them is known. They are not changed here.
