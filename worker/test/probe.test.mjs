// Probe timing and alert tests for NeoTech/agent-swarm#20 with a fake clock and local broker.

import assert from "node:assert/strict";
import { test } from "node:test";
import { checkHealth, makeProbe } from "../scripts/probe.mjs";
import { startBroker } from "./support/broker.mjs";

test("the probe emits one outage and recovery after three failures in a row", async () => {
  const events = [];
  let healthy = false;
  const poll = makeProbe({
    health: () => healthy,
    roundTrip: () => true,
    emit: (event) => events.push(event),
  });

  await poll();
  await poll();
  assert.deepEqual(events, []);
  healthy = true;
  await poll();
  healthy = false;
  await poll();
  await poll();
  assert.deepEqual(events, []);
  await poll();
  await poll();
  assert.deepEqual(events, ["outage"]);
  healthy = true;
  await poll();
  await poll();
  assert.deepEqual(events, ["outage", "recovered"]);
});

test("the deep probe runs each fifteen minutes and keeps its nonce across failures", async () => {
  const attempts = [];
  const events = [];
  let time = 0;
  let delivered = true;
  const poll = makeProbe({
    health: () => true,
    roundTrip: (nonce) => {
      attempts.push(nonce);
      time += 5000;
      if (!delivered) throw new Error("mock connection failed");
      return true;
    },
    emit: (event) => events.push(event),
    now: () => time,
  });
  await poll();
  time = 14 * 60_000;
  await poll();
  assert.equal(attempts.length, 1);
  time = 15 * 60_000;
  delivered = false;
  await poll();
  await poll();
  await poll();
  assert.deepEqual(events, ["outage"]);
  assert.notEqual(attempts[0], attempts[1]);
  delivered = true;
  await poll();
  assert.deepEqual(attempts.slice(1), Array(4).fill(attempts[1]));
  assert.deepEqual(events, ["outage", "recovered"]);
});

test("the probe reads the readiness result over HTTP", async (t) => {
  const broker = await startBroker({ listen: true });
  t.after(() => broker.dispose());
  const url = await broker.ready;
  assert.equal(await checkHealth(new URL("/health", url)), true);
  assert.equal(await checkHealth(new URL("/missing", url)), false);
});
