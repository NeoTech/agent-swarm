# 276: broker feature list in `/health`

- **Status**: proposed

## Chosen

- `GET /health` (public and channel route) has `features`: a sorted,
  frozen list of names from `worker/src/features.ts`. The first list has
  the optional features that ship today and map to one section of
  docs/protocol.md: `aliases`, `audit`, `bridge`, `inbox`, `login`,
  `metrics`, `next`, `preflight`, `presence`, `profiles`, `recovery`,
  `workflow`. A test checks that docs/protocol.md has a row for each name.
  A second test sends one request to a route of each name and checks
  that the router knows the route. A new name without a route probe
  fails that test.
- `workflow` is the review reservations and merge order (section 20,
  `POST .../queue`). `bridge` is the GitHub bridge (section 24,
  `POST .../bridge/leases`). `recovery` is the `backup` and `recovery`
  routes (section "Recovery and backup operations"). These routes shipped
  before #276. If a later broker added the names, each broker of this
  build would have the routes but not the names, and a newer CLI would
  skip a step that works (review of PR #279).
- A name has the form `[a-z][a-z0-9-]{0,31}`. A broker adds a name when
  the routes ship and never removes a name in protocol 1.
- The CLI gets `coor::features`: `support`, `require` and `require_on`.
  `require_on` reads public health, runs the protocol check, then the
  feature check. A missing name gives `CoorError::Unsupported` with the
  line `broker v<version> has no '<name>': skipped` and exit code 3.
- Exit code 3. The old builds used 3 for "not implemented"
  (docs/requirements.md, decision 5.4). The meaning is close: "this command
  did not run here". The codes 1, 2, 4, 5, 6, 10 and 20 have other meanings.
- A broker without `features` (built before #276) gives `Unknown`. The CLI
  then calls the route, and the answer decides. If it refused, each new
  CLI would skip each feature on each older broker.
- A `features` field that is not a list of valid names is bad broker data
  (`CoorError::Protocol`, exit code 1). The edge validates the data.
- No command uses the check yet. `coor preflight` keeps its `404` rule
  (section 25), so it needs no extra health request. The next new feature
  (`status`, #268) calls `features::require_on` and adds its name to the
  Worker list.
- The protocol rule (issue item 3) is in section 12: the broker accepts
  the old and the new version for one release, and the CLI checks
  `protocols`, or else `protocol`. `coor version` and `coor doctor`
  already print the protocol of the CLI.

## Dropped

- A `version` field or a version compare. #275 owns the broker version.
- A list of every route. It would be long and the CLI needs only the
  optional features.
- A health request in `coor preflight`. It adds a request on each loop
  pass and the `404` rule already gives the same result.
- A new exit code above 6 (for example 7). Code 3 is free in the current
  CLI and its old meaning is close.
