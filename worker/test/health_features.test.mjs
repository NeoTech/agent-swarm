// Tests of the broker feature list of NeoTech/agent-swarm#276 in GET /health (docs/protocol.md, section 12), through Miniflare.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { BROKER_FEATURES, FEATURE_NAME } from "../dist/features.js";
import { BASE, auth, startBroker } from "./support/broker.mjs";

const PROTOCOL = readFileSync(new URL("../../docs/protocol.md", import.meta.url), "utf8");

test("public and channel health list the same sorted broker features", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  const pub = await (await mf.dispatchFetch("http://localhost/health")).json();
  const scoped = await (await mf.dispatchFetch(`${BASE}/health`, { headers: auth() })).json();
  assert.deepEqual(pub.features, [...BROKER_FEATURES]);
  assert.deepEqual(scoped.features, pub.features);
  assert.ok(pub.features.includes("preflight"), "preflight (#265) is a broker feature");
  assert.deepEqual([...pub.features].sort(), pub.features, "the list is sorted");
  assert.equal(new Set(pub.features).size, pub.features.length, "no name repeats");
  for (const name of pub.features) assert.match(name, FEATURE_NAME);
});

test("the feature list cannot be changed at run time", () => {
  assert.ok(Object.isFrozen(BROKER_FEATURES));
});

test("docs/protocol.md names each broker feature", () => {
  for (const name of BROKER_FEATURES) {
    assert.ok(PROTOCOL.includes(`| \`${name}\` |`), `docs/protocol.md has no row for '${name}'`);
  }
});
