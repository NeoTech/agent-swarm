# 394: lease metadata through the broker

Status: taken by the author of the change under Contributor Trust. It
differs from decisions 96 and 125. The maintainer can reverse it.

## Choice

- The web console reads title, state and labels of each leased issue or PR
  from `GET /console/github/<owner>/<repo>/issues/<N>` of the broker. The
  browser no longer calls `api.github.com`. The page policy now has
  `connect-src 'self'`.
- The broker asks GitHub one time for each target and keeps the answer 5
  minutes in the memory of the isolate. Concurrent asks share one request.
  A missing target or a failed read is kept 1 minute. At most 500 targets are
  kept.
- The Worker secret `COOR_GITHUB_TOKEN` is optional. It must be a read-only
  token for public data. Without it the broker asks without a login.
- A limit answer pauses all reads until the reset time (at least 1 minute).
  The broker keeps the last good data and answers `429` with `retry_at`. The
  page shows the time of the next try.
- A lease with a `pr` field shows `pr:<N>` with the PR link, and the Doing
  value `issue` (with the issue link, as with data), also without GitHub data.
  `issue?` is only for a lease without a PR and without data.
- The route serves only repositories that are known channels of the broker
  (the channel directory). Any other repository gets `404` before any GitHub
  read. A console user cannot make the broker read another repository, and
  cannot fill the cache with targets of other repositories.
- A shared read that runs longer than 10 seconds is dropped, so a cancelled
  request cannot block a target. The broker logs the status code of a GitHub
  answer other than 200, 404, 410 and the limit codes (for example 401 for a
  wrong token). A 5xx answer or a failed fetch keeps the last good data for
  1 more minute.

## Reason

All tabs on one address share 60 browser calls an hour. A board of 30 leases
lost all titles in less than an hour (issue #394). One shared server read
removes the multiplication by tabs and allows the 5000 calls an hour of a
token.

## Differences from earlier decisions

- Decision 125 did not add a broker proxy or a GitHub credential. Decision 96
  said not to replace the GitHub App with a personal token. This change adds
  a route and an optional token. The token only reads public data. It is not
  a claim, a queue or a lease input, and it never writes to GitHub. A broker
  without the token works as before the change, with the limit of the broker
  address. The maintainer must confirm the token source (a fine-grained
  token without any permission, or none).

## Dropped

- The browser login of a signed-in viewer (#381) as the GitHub credential:
  it needs the OAuth token in the browser and a new scope decision.
- A cache in the Durable Object or the Cache API: the isolate cache is
  enough to fix the limit, and a new isolate only costs one more read.
- The terminal console `coor console` keeps its own GitHub reads.
