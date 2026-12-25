// Public probe cache and limit tests for NeoTech/agent-swarm#64 using the Node test runner and a mock Durable Object.

import assert from "node:assert/strict";
import { test } from "node:test";
import worker from "../dist/index.js";
import { PUBLIC_HEALTH_LIMIT } from "../dist/health.js";

test("public health shares one probe per period and limits each IP", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 0 });
  let calls = 0;
  let fail = false;
  const observations = [];
  const env = {
    CHANNEL: {
      idFromName: (name) => name,
      get: (name) => ({
        fetch: async (_url, options) => {
          if (name !== "_probe") {
            observations.push(JSON.parse(options.body));
            return new Response(null, { status: 204 });
          }
          calls++;
          return fail
            ? new Response(null, { status: 500 })
            : Response.json({ last_seq: 0, broker_time: new Date().toISOString() });
        },
      }),
    },
  };
  const get = (ip, forwarded = ip) =>
    worker.fetch(
      new Request("https://broker.test/health", {
        headers: { "CF-Connecting-IP": ip, "X-Forwarded-For": forwarded },
      }),
      env,
    );

  const burst = await Promise.all(Array.from({ length: PUBLIC_HEALTH_LIMIT }, () => get("192.0.2.1")));
  assert.equal(calls, 1);
  for (const response of burst) {
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("Cache-Control"), "no-store");
    assert.equal((await response.json()).broker_time, new Date(0).toISOString());
  }
  const limited = await get("192.0.2.1", "198.51.100.1");
  assert.equal(limited.status, 429);
  assert.equal(limited.headers.get("Retry-After"), "20");
  assert.equal((await get("192.0.2.2")).status, 200);
  assert.equal(calls, 1);

  t.mock.timers.tick(19_999);
  assert.equal((await get("192.0.2.2")).status, 200);
  assert.equal(calls, 1);

  t.mock.timers.tick(1);
  fail = true;
  const failures = await Promise.all([get("192.0.2.1"), get("192.0.2.2")]);
  assert.deepEqual(
    failures.map((response) => response.status),
    [503, 503],
  );
  assert.equal((await get("192.0.2.1")).status, 503);
  assert.equal(calls, 2);

  t.mock.timers.tick(20_000);
  fail = false;
  assert.equal((await get("192.0.2.1")).status, 200);
  assert.equal(calls, 3);
  assert.equal(observations.filter((entry) => entry.route === "health" && entry.status === 503).length, 3);
  assert.equal(observations.filter((entry) => entry.status === 429).length, 1);
  assert.equal(observations.length, PUBLIC_HEALTH_LIMIT + 7);
});
