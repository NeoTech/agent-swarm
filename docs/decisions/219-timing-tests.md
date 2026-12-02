# Issue 219 decision record

Status is proposed - waits for the maintainer.

- The two failures come from the tests, not from the product. The broker
  renews and expires leases by its own clock correctly. The console keeps the
  newest snapshot of an agent correctly. Drop a product change.
- Lease tests judge each answer by the broker clock in that answer (`now`,
  `taken_at`, `expires_at`, the expire message `ts`), never by the test
  clock. A runner that stalls longer than the limit makes the lease expire
  correctly. The test then takes a new lease and tries again, at most 5
  times. A lease that ends before its expiry, or a second holder before the
  expiry, fails at once. Drop a larger limit only: it makes a stall less
  likely but does not remove the dependence on real time. Drop a test clock
  in the Worker: it is product code for a test-only problem.
- The alarm check sends no request while it waits, so only the alarm can end
  the lease. Before, the heartbeats of other agents also expired it.
- The console fixtures use one fixed time, and the page gets a fixed `Date`
  through the test helper (`browser({ now })`). Drop fake timers: the helper
  already records the page timers and the tests call them.
- A counted loop of short sleeps becomes `waitFor` with a deadline
  (`worker/test/support/wait.mjs`). A slow runner then only waits longer.
- Keep the short sleeps before a negative check ("no token in a log", "no
  second snapshot"). A slow runner cannot make these fail falsely.
- Move the expiry test to `worker/test/lease_expiry.test.mjs` and the lease
  schema check to `worker/test/support/leases.mjs`, so that
  `leases.test.mjs` stays below 400 lines.
