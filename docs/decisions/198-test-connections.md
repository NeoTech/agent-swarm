# 198: The worker tests keep their connections to workerd open

- **Status**: proposed.
- **Chosen**: the test support (`worker/test/support/connections.mjs`)
  makes two changes. Product code does not change.
  - It keeps the connection of a `dispatchFetch` request to workerd open for
    the next request. Miniflare sets the undici option `reset` on each such
    request. The test support clears that option, and only for a request
    that has the Miniflare header `MF-Original-URL`. It does this in the
    `dispatch` of `undici.Pool`.
  - `startBroker` reads each answer body of `dispatchFetch` to its end and
    gives the test an answer in memory. A WebSocket upgrade stays as it is.
    An unread body holds its connection, and then the next request opens a
    new one.
- **Why**: Miniflare opens a new TCP connection for each `dispatchFetch` and
  closes it after the answer. A closed connection stays in TIME_WAIT for
  2 * MSL (30 s on macOS, `net.inet.tcp.msl` 15000). One full `npm test`
  made about 3,000 to 4,500 loopback connections. About six runs in 30 s
  used up the 16,384 local ports (49152-65535): `EADDRNOTAVAIL`, then a hang.
  `delivery.test.mjs` alone made 1,127 connections (one for each request).
  With the change a full run makes about 600, and 20 runs in a row pass.
  The tests never restart workerd (no `setOptions`), so a kept connection
  does not go stale.
- **Dropped**:
  - Send fewer requests in the large tests (the 1,003-message backlog): this
    fixes one file, and each new test brings the problem back.
  - Our own `dispatchFetch` on a keep-alive `Pool`: it copies more Miniflare
    internals (headers, the error revival of a 500, `Content-Encoding`).
  - A shorter TIME_WAIT (`sysctl net.inet.tcp.msl`): a change to the
    machine, not to the tests, and it needs root.
  - Run the test files one at a time: slower, and the count of connections
    does not change.
