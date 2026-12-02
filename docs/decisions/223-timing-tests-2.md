# Issue 223 decision record

Status is proposed - waits for the maintainer.

- The failure comes from the tests, not from the product. The test held the
  Cloudflare credentials lock with a plain `File` and released it with
  `drop`. A process that a different test thread starts gets a copy of each
  open descriptor until its exec. A `flock` lock stays while one copy is
  open, so the next `coor admin cloudflare init` found the lock held. The
  product lock (`cursor::Lock`) already unlocks explicitly (#171, #193). Do
  not change the product: the lock rule stays the same.
- The CLI tests hold a lock only through `common::run::hold_lock`. Its
  `release` calls `File::unlock`, so the lock ends at a known point, also
  while a copy is open. The class has three tests:
  `admin_refuses_a_concurrent_credential_change`,
  `another_process_cannot_flush_a_locked_outbox` and
  `a_concurrent_send_waits_for_a_brief_outbox_lock`.
- Each of these tests keeps a copy of the descriptor (`HeldLock::copy`) open
  across the next command. This makes the runner failure happen on each run
  with the old `drop`. `cli/tests/held_lock.rs` pins the rule: a plain close
  leaves the lock with a copy (Unix only: on Windows a child process gets no
  copy, because the Rust standard library makes handles that a child does
  not inherit), and `release` ends it. On Windows the explicit unlock also
  helps: the system can release the lock of a closed handle some time later.
- Keep the 200 ms pause of `a_concurrent_send_waits_for_a_brief_outbox_lock`.
  The result does not depend on it: a child that tries the lock in the pause
  waits for the release, and a slower child finds the lock free. A child
  that stalls does not cause a failure: it finds the lock free when it
  continues. One limit: `Outbox::open` starts its 2 s timer when it first
  tries the lock. If the test thread stalls for more than 2 s after that
  point and before `release`, the child stops its retry loop and fails. Drop a
  helper process that reports the wait: no portable way shows that a process
  waits for an advisory lock.
- The worker tests wait for each asynchronous `workerd` log line with
  `waitForLog` (`worker/test/support/wait.mjs`), a `waitFor` with a deadline.
  The fixed tests are `tokens.test.mjs` (forced release),
  `permissions.test.mjs` rows 6 and 7, and `login.test.mjs` (token login).
- This changes one rule of `219-timing-tests.md`: a negative check ("no
  token in a log") now first waits for the last audit line of the test
  (`token_e2e.test.mjs`: `kill_switch`; `console.test.mjs`: the revocation),
  in place of a fixed sleep. Each audit line goes to stdout in order, so the
  check sees each stdout line of the earlier steps. A stderr line has no
  order with stdout; the fixed sleep did not give that order either. A slow
  runner then only waits longer.
- Keep the negative checks that have no audit line to wait for
  (`console.test.mjs` console messages, `web_console.test.mjs`). They cannot
  fail by timing.
- Proof: each changed test ran 50 times under CPU load (two busy processes
  for each CPU) with 0 failures.
