# Broker metrics

Status: proposed - waits for the maintainer.

## Choice

Use JSON metrics for each channel. Require the `admin` role. Keep the
existing admin secret rule: it can use token routes only. Use the short
`/metrics` route with an explicit channel query. Keep the normal channel
route as well. The token has no channel name, so the short route needs a
channel selector.

Store totals and the current UTC hour in SQLite. Store lease and message
counters in the transaction of the operation. Keep public HTTP counts in
one reserved Durable Object of the existing class. Keep channel HTTP
counts in the channel object. Anonymous requests and HTTP 401 use the
public object. An anonymous request must not create a channel object
only for a metric. An admin token must not expose the
traffic of another channel. Count HTTP responses at the Worker edge, so
counts include invalid input, auth refusals, cached health responses,
and HTTP 503. Use fixed route names. Never store request paths or queries.

Count a lease refusal when a different agent holds the requested key.
This is the collision count requested by #86. Count heartbeat renewals
per lease. Record lease hold durations in fixed cumulative buckets.

The broker has no review queue, merge queue, or hold state. Report these
gauges as `null`. Do not infer a hold from free text. Queue depth, oldest
entry age, hold source, and queue wait histograms wait for their owning
features, including #82. The review limit remains one lock.

## Reasons and limits

SQLite survives object sleep and deployment. It also permits rollback
with the lease or message. A fixed histogram bounds storage use. Current
hour counts permit rate checks without an unbounded history table.

HTTP accounting adds one internal Durable Object request per external
request. It also adds SQLite writes. No production load or Cloudflare
bill was measured. This cost needs the maintainer's review.

An HTTP accounting failure must not replace an accepted message response
with an error. Log the failure and return the original response. An HTTP
counter can therefore miss a response during a storage outage. Operation
counters still use the transaction of the operation.

## Dropped

- Counters in Worker memory: object sleep and isolate changes lose them.
- Counts from client logs: clients can miss refusals and parse errors.
- Raw route paths: they can expose secrets and use unbounded storage.
- A Prometheus dependency: the JSON response needs no new dependency.
- Queue or hold state created only for metrics: those features need their
  own protocol and permission rules.
- A retained hourly history: the current hour and lifetime totals meet
  the first monitoring need with bounded storage.
