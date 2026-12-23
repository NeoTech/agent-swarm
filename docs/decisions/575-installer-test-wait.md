# Issue 575 decision record

Status is proposed - waits for the maintainer.

- The failure comes from the test, not from the installer. The mock server
  started its 10 s limit before the test started PowerShell. In the two failed
  runs, no request came in 10 s. The server thread stopped and closed its port.
  The request of PowerShell came later and was refused ("An error occurred
  while sending the request"). The two runs failed in the first of the three
  PowerShell starts of the test. The logs do not show why that start was slow.
- The mock server of `release_latest_tests.rs` now waits until its client
  ends. This wait has no clock. The test stops the server after the PowerShell process
  ended. A failed assertion also stops it, because the stop is a drop.
- After the client connected, a read ends after 10 s, as before. A client that
  sends only a part of its request then fails the test and does not hang it.
- The test now also checks that each server sent its answer.
- Drop a larger limit: it makes the failure less likely, but the result still
  depends on real time (`219-timing-tests.md`).
- Drop a first PowerShell start that only warms the runner: it is slower, and
  the next start can be slow too.
- `accept_within_limit` keeps its 10 s for the other tests. Their clients run
  in the test process.
- The test has no limit for a PowerShell process that never ends. This is as
  before. `HttpClient` stops a request after 60 s, and the CI job stops after
  30 minutes.
