# A build slot ends 3 hours after its take

Status: proposed. Issue: #409.

## Chosen

- Option 1 of the issue: a hard age limit on each `file:build/<host>/<n>`
  lease. The broker sets it at the take. A heartbeat or a second take never
  moves the expiry past it. The broker clock decides, as for the review lock.
- The limit is a fixed constant, `BUILD_LIMIT_MS`, 3 hours. The issue gives
  3 hours as its example. A test broker can set a shorter limit with
  `COOR_TEST_BUILD_LIMIT_MS`, as for the review limit.
- Only a real slot key (`SLOT_KEY` in `worker/src/build_rules.ts`) gets the
  limit. A hot-file lease on a repo path under `build/` (for example
  `file:build/Dockerfile`) gets no limit.

## Why

- The issue asks for one of the two options. Option 1 needs only a broker
  change, and the broker clock already ends the review lock in the same way.
- The issue says the limit is "set by the admin rules". The admin rules have
  no field for it now. A new field is a new admin protocol change. The
  constant gives the safe behaviour now. A later change can make it a rule.

## Dropped

- Option 2, `coor queue build take --pid <pid>`: the broker cannot see a
  process, so this needs a client that watches the process and releases the
  slot. It is a separate change.
- A limit in the admin rules: see above.
