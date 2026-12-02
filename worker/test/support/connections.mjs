// Test support: keeps the test connections to the local workerd few, so that runs in a row do not use up the local ports (issue #198); Fetch standard (Response, null body status), RFC 9112 section 9 (persistent connections), undici Dispatcher API.

import { CoreHeaders } from "miniflare";
import { Pool } from "undici";

/*
 * Miniflare sends each `dispatchFetch` on a new TCP connection and closes it
 * after the answer (undici option `reset`). Each closed connection stays in
 * TIME_WAIT for 2 * MSL (30 s on macOS). One full `npm test` made about 3,000
 * to 4,500 such connections, so about six runs in 30 s used up the 16,384
 * local ports: EADDRNOTAVAIL, then a hang.
 *
 * The tests do not restart workerd (no `setOptions`), so a connection can
 * carry the next request. This keeps the connection open for a request that
 * `dispatchFetch` sends to workerd, and for no other request.
 */
const dispatch = Pool.prototype.dispatch;
Pool.prototype.dispatch = function keepTestConnection(options, handler) {
  const headers = options.headers;
  if (options.reset === true && typeof headers?.get === "function" && headers.get(CoreHeaders.ORIGINAL_URL) !== null) {
    options.reset = false;
  }
  return dispatch.call(this, options, handler);
};

/** Answers that have no body by the Fetch standard (Response constructor). */
const NULL_BODY_STATUS = new Set([101, 103, 204, 205, 304]);

/**
 * Read each answer of `mf.dispatchFetch` to its end before the test gets it.
 * A connection goes back to the pool only when its answer body is read. Many
 * tests read only the status, so without this each such request needs a new
 * connection. A WebSocket upgrade (HTTP 101) is given as it is.
 */
export function bufferAnswers(mf) {
  const dispatchFetch = mf.dispatchFetch;
  mf.dispatchFetch = async (input, init) => {
    const res = await dispatchFetch(input, init);
    if (res.webSocket) return res;
    const body = await res.arrayBuffer();
    return new Response(NULL_BODY_STATUS.has(res.status) ? null : body, {
      status: res.status,
      statusText: res.statusText,
      headers: res.headers,
    });
  };
}
