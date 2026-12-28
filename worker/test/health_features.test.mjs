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

/** One request to a route of each broker feature. Add a probe when you add a name. */
const PROBES = {
  aliases: ["GET", "aliases"],
  audit: ["GET", "audit"],
  bridge: ["POST", "bridge/leases"],
  "build-slots": ["GET", "build"],
  churn: ["GET", "churn"],
  // #463: the client kind is a field of the presence route.
  "client-kind": ["GET", "presence"],
  // #679: `free_builds` is a field of the host snapshot.
  "free-builds": ["GET", "host"],
  "host-metrics": ["GET", "host"],
  inbox: ["GET", "inbox"],
  login: ["GET", "login/config"],
  metrics: ["GET", "metrics"],
  models: ["GET", "model"],
  next: ["POST", "next"],
  preflight: ["POST", "preflight"],
  presence: ["GET", "presence"],
  "profile-remove": ["DELETE", "profiles?agent_id=worker"],
  profiles: ["GET", "profiles"],
  recovery: ["GET", "backup/export"],
  "remote-update": ["POST", "messages"],
  runners: ["POST", "runners"],
  "take-start": ["POST", "leases"],
  workflow: ["POST", "queue"],
};

/** True when the edge router does not know the route. */
async function unknownRoute(res) {
  const text = await res.text();
  if (res.status !== 404) return false;
  try {
    const body = JSON.parse(text);
    return body?.error?.code === "not_found" && body.error.message === "unknown route";
  } catch {
    return false;
  }
}

test("each broker feature has its routes", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  assert.deepEqual(Object.keys(PROBES), [...BROKER_FEATURES], "each feature has exactly one probe");
  const probe = (method, path) =>
    mf.dispatchFetch(`${BASE}/${path}`, {
      method,
      headers: { ...auth("probe-admin:admin"), "Content-Type": "application/json" },
      ...(method === "POST" ? { body: "{}" } : {}),
    });
  assert.ok(await unknownRoute(await probe("GET", "no-such-feature")), "the control route is unknown");
  for (const [name, [method, path]] of Object.entries(PROBES)) {
    const answer = await probe(method, path);
    assert.ok(!(await unknownRoute(answer)), `feature '${name}' has no route ${method} ${path}`);
  }
});
