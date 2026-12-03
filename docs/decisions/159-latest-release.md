# Latest release target for the console version marks

Status: decided by the worker of #159. The maintainer can change it.

## Problem

The console compared each client version with `broker.latest_release`.
The broker set it to the bundle version. A broker built from `main` has
a dev version, and a dev target gives no update marks. Thus an agent on
`0.1.1` looked current on a `0.1.2-dev.7` broker.

## Chosen

- The broker reads `GET /repos/<repo>/releases/latest` from the GitHub
  REST API. This endpoint gives the newest release that is not a draft
  and not a prerelease. The broker checks the `draft` and `prerelease`
  fields again and accepts only a SemVer release tag (`v` prefix
  optional).
- The request has a `User-Agent: coor-broker/<version>` header and a
  5-second timeout. It sends no token. An answer larger than 1 MB is
  refused.
- The cache is in memory, one for each Worker isolate. A good answer is
  used for one hour. After a failure the next try waits five minutes. A
  failure keeps the last good value and logs one line with the HTTP
  status or the error name.
- A console snapshot never waits for the lookup. It gives the cached
  value and starts a refresh with `ctx.waitUntil`. Until the first good
  answer, the target is the bundle version (the earlier behaviour).
- Order of the target: the valid `COOR_LATEST_RELEASE` variable, then
  the looked-up release, then the bundle version. With
  `COOR_LATEST_RELEASE` set, the broker does no lookup.
- The repository is `NeoTech/agent-swarm`. The Worker variable
  `COOR_RELEASE_REPO` can name a fork (`<owner>/<repo>`) or stop the
  lookup (`off`). The broker has no other record of its source
  repository.
- The console code does not change: it already prefers
  `latest_release` to `version`.

## Risks (follow-up of #168)

- Rate limit. Cloudflare outbound addresses are shared, so other Workers
  can use up the unauthenticated GitHub limit (60 requests an hour)
  first. GitHub then answers 403 or 429. The broker keeps the last good
  value, logs the HTTP status and tries again after five minutes. A
  broker with no good value yet shows the bundle version, so a dev
  broker can give no update marks for a while. This is accepted.
- Later options, not built: an optional read-only token in a Worker
  secret, or the last good value in Durable Object storage.
- A bad `COOR_RELEASE_REPO` uses the default repository and logs one line
  for each new bad value. The names `.` and `..` are refused.
- The 1 MB limit counts bytes. The broker checks `Content-Length` first
  and stops reading at the limit.
- A synchronous throw of `fetch` cannot stop later refreshes: the
  in-flight mark is cleared only when it is still the same promise.

## Dropped

- A lookup on each snapshot. The console polls every five seconds, and
  the unauthenticated GitHub limit is 60 requests each hour.
- A cache in Durable Object storage. It survives an isolate restart, but
  it adds a storage route for one value. A new isolate gets the value on
  its first refresh, a few seconds later.
- A wait with a short timeout on the first snapshot. The issue asks that
  no snapshot waits for GitHub.
- A change to the CLI console. It compares the broker version with its
  own version and does not show the client version of each agent.

This replaces the "Drop a release lookup" part of
`132-client-versions.md`.

The target order is changed by `275-broker-version-target.md`: a release
broker is its own target and does no lookup.
