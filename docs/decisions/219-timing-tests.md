# Issue 219 decision record

Status is proposed - waits for the maintainer.

- The two failures come from the tests, not from the product. The broker
  renews and expires leases by its own clock correctly. The console keeps the
  newest snapshot of an agent correctly. Drop a product change.
- One rule for each worker test: no test asserts on a lease or session state
  that real elapsed time can change between the action and the assertion.
- Lease tests judge each answer by the broker clock in that answer (`now`,
  `taken_at`, `expires_at`, the expire message `ts`), never by the test
  clock. A runner that stalls longer than the limit makes the lease expire
  correctly. The test then proves the stall by the broker clock, takes a new
  lease and tries again, at most 5 times. A lease that ends before its
  expiry, a lease that is live after its expiry, or a second holder before
  the expiry, fails at once. Drop a larger limit only: it makes a stall less
  likely but does not remove the dependence on real time. Drop a test clock
  in the Worker: it is product code for a test-only problem.
- `keepAlive` asserts that each live answer has `now` before the last expiry
  and before the new expiry. It has a deadline, so a lease that never ends
  fails the test and does not hang it.
- A check that needs a later broker clock first waits until the broker clock
  is past each time that it compares (for example both `taken_at` values of
  two leases, or the `last_seen` before an action). The wait reads the broker
  clock from an answer that does not change the checked state.
- The alarm check sends no request while it waits, so only the alarm can end
  the lease. Before, the heartbeats of other agents also expired it.
- The console fixtures use one fixed time, and the page gets a test `Date`
  through the test helper (`browser({ now })`). `now` can be a function, so a
  test moves the page clock explicitly (the 1500 ms `g` key prefix). Drop
  fake timers: the helper already records the page timers and the tests call
  them.
- Each wait is `waitFor` with a deadline (`worker/test/support/wait.mjs`),
  also for an asynchronous log line and a file that a CLI writes. A slow
  runner then only waits longer.
- Keep the short sleeps before a negative check ("no token in a log", "no
  second snapshot"). A slow runner cannot make these fail falsely.
- Move the expiry test to `worker/test/lease_expiry.test.mjs` and the lease
  schema check to `worker/test/support/leases.mjs`, so that
  `leases.test.mjs` stays below 400 lines.
