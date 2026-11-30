# 64. Public health probe cache and limit

Status: proposed - waits for the maintainer (implemented and tested locally)

Use a 20-second cache in each Worker isolate. Share each probe in
progress. Store the status and body of both success and failure results.
This limits object calls during a burst and during an outage. Each
response retains `Cache-Control: no-store`. A successful or failed result can be up to
20 seconds old.

Allow 30 public checks per IP in each 20-second window. Use the
`CF-Connecting-IP` header. Requests without a usable value share one
counter. Keep at most 4,096 counters. If the table is full, refuse new
entries until the next window. This bounds memory use. The counters and
cache are local to each isolate.

The Cache API would add a cache lookup to each public check. Concurrent
cache misses would still need a way to share the probe. The isolate
cache needs no additional service or binding.

See [Cloudflare Workers I/O rules][io] and [Cloudflare HTTP headers][headers].

[io]: https://developers.cloudflare.com/workers/observability/errors/#cannot-perform-io-on-behalf-of-a-different-request
[headers]: https://developers.cloudflare.com/fundamentals/reference/http-headers/#cf-connecting-ip
