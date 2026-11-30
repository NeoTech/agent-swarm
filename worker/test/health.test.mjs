// Health route tests for NeoTech/agent-swarm#20 using Cloudflare Durable Objects through Miniflare.

import assert from "node:assert/strict";
import { test } from "node:test";
import { BASE, auth, send, startBroker } from "./support/broker.mjs";
import { issueToken, revoke, startTokenBroker } from "./support/tokens.mjs";
import worker from "../dist/index.js";

test("public health reads a fixed object and channel health reads the authorized channel head", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  const sent = await send(mf, { to: "group:worker", body: "health test" });
  assert.equal(sent.status, 201);
  const { seq } = await sent.json();

  const unauthorized = await mf.dispatchFetch(`${BASE}/health`);
  assert.equal(unauthorized.status, 401);
  const before = Date.now();
  const response = await mf.dispatchFetch(`${BASE}/health`, { headers: auth() });
  assert.equal(response.status, 200);
  assert.equal(response.headers.get("Cache-Control"), "no-store");
  const scoped = await response.json();
  assert.equal(scoped.last_seq, seq);
  assert.ok(Date.parse(scoped.broker_time) >= before);
  assert.ok(Date.parse(scoped.broker_time) <= Date.now());

  const publicResponses = await Promise.all(
    Array.from({ length: 8 }, () => mf.dispatchFetch("http://localhost/health")),
  );
  for (const publicResponse of publicResponses) {
    assert.equal(publicResponse.status, 200);
    assert.equal((await publicResponse.json()).last_seq, 0);
  }
  for (const [path, method, status] of [
    ["/health", "POST", 405],
    ["/health?channel=x", "GET", 400],
  ]) {
    assert.equal((await mf.dispatchFetch(`http://localhost${path}`, { method })).status, status);
  }
});

test("public health fails when the object is unreachable or gives a bad answer", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 0 });
  for (const fetch of [
    () => {
      throw new Error("object unavailable");
    },
    () => Response.json({ error: "storage unavailable" }, { status: 500 }),
    () => Response.json({ last_seq: -1, broker_time: "invalid" }),
  ]) {
    t.mock.timers.tick(20_000);
    const env = { CHANNEL: { idFromName: () => "id", get: () => ({ fetch }) } };
    const response = await worker.fetch(new Request("https://broker.test/health"), env);
    assert.equal(response.status, 503);
    assert.equal(response.headers.get("Cache-Control"), "no-store");
    assert.equal((await response.json()).error.code, "unavailable");
  }
});

test("channel health refuses a forged internal header and a revoked reader", async (t) => {
  const { mf, secret } = await startTokenBroker();
  t.after(() => mf.dispose());
  const issued = await issueToken(mf, secret, "probe-reader", "reader");
  const scoped = (headers) => mf.dispatchFetch(`${BASE}/health`, { headers });
  const forged = await scoped({
    "x-coor-auth": JSON.stringify({ kind: "dev", agent: "probe-reader", role: "reader" }),
  });
  assert.equal(forged.status, 401);

  const headers = { Authorization: `Bearer ${issued.token}` };
  assert.equal((await scoped(headers)).status, 200);
  assert.equal((await revoke(mf, secret, { token_id: issued.token_id })).status, 200);
  assert.equal((await scoped(headers)).status, 401);
});
