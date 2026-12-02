// Tests of the test support of issue #198: a dispatchFetch request to workerd keeps its connection, so runs in a row do not use up the local ports. No Cloudflare account is used.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { CoreHeaders } from "miniflare";
import { Pool } from "undici";
import "./support/connections.mjs";
import { BASE, auth, startBroker } from "./support/broker.mjs";

/** A local HTTP server that counts its TCP connections. */
async function countingServer(t) {
  let connections = 0;
  const server = createServer((req, res) => res.end("ok"));
  server.on("connection", () => (connections += 1));
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => new Promise((resolve) => server.close(resolve)));
  return { origin: `http://127.0.0.1:${server.address().port}`, connections: () => connections };
}

/** Send `count` requests one after the other, with the undici option `reset` as Miniflare sets it. */
async function sendResetRequests(origin, count, headers) {
  const pool = new Pool(origin);
  try {
    for (let i = 0; i < count; i++) {
      const answer = await pool.request({ path: "/", method: "GET", headers, reset: true });
      await answer.body.text();
    }
  } finally {
    await pool.close();
  }
}

test("a dispatchFetch request to workerd keeps its connection for the next request", async (t) => {
  const server = await countingServer(t);
  await sendResetRequests(server.origin, 20, new Headers({ [CoreHeaders.ORIGINAL_URL]: "http://localhost/" }));
  // Without the support, each request opens its own connection (20). A request
  // can start before the pool sees the last connection free, so allow a few.
  assert.ok(server.connections() <= 4, `${server.connections()} connections for 20 requests`);
});

test("a request that is not from dispatchFetch keeps the reset option", async (t) => {
  const server = await countingServer(t);
  await sendResetRequests(server.origin, 3, new Headers({ Accept: "text/plain" }));
  assert.equal(server.connections(), 3);
});

test("each dispatchFetch answer is read to its end, and a WebSocket upgrade stays as it is", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  // A body that the test does not read no longer holds a connection.
  const unread = await mf.dispatchFetch(`${BASE}/messages`, { headers: auth() });
  assert.equal(unread.status, 200);
  assert.equal(unread.bodyUsed, false);
  assert.equal((await unread.json()).last_seq, 0);
  const stream = await mf.dispatchFetch(`${BASE}/stream`, { headers: { ...auth(), Upgrade: "websocket" } });
  assert.equal(stream.status, 101);
  assert.ok(stream.webSocket);
  stream.webSocket.accept();
  stream.webSocket.close(1000, "done");
});
