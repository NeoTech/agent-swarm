// Tests of an exact release during a deployment (NeoTech/agent-swarm#566): the new Worker calls a channel object of an older version, which ignores `lease_id`. The object is a stand-in with the lease routes of that version (docs/protocol.md, section 7).

import { test } from "node:test";
import assert from "node:assert/strict";
import worker from "../dist/index.js";
import { auth } from "./support/broker.mjs";

const KEY = "file:pr/51";
const ROUTE = `http://localhost/v1/channels/NeoTech/mixed/leases/${encodeURIComponent(KEY)}`;

const notFound = (message) => Response.json({ error: { code: "not_found", message } }, { status: 404 });

/** An object of an older version: `/lease/release` ends the live lease of the key, and an unknown route gets 404. */
function oldObject(live) {
  const stub = {
    async fetch(url, init) {
      if (new URL(url).pathname !== "/lease/release") return notFound("unknown route");
      const { key } = JSON.parse(init.body);
      const lease = live.get(key);
      if (lease === undefined) return notFound(`no live lease has the key ${key}`);
      live.delete(key);
      return Response.json({ op: "release", ...lease });
    },
  };
  const env = { COOR_DEV_AUTH: "insecure-local", CHANNEL: { idFromName: (name) => name, get: () => stub } };
  return async (query) => {
    const answer = await worker.fetch(new Request(`${ROUTE}${query}`, { method: "DELETE", headers: auth() }), env);
    return { status: answer.status, body: await answer.json() };
  };
}

test("an object of an older version does not end a newer lease for an exact release", async () => {
  const live = new Map([[KEY, { key: KEY, holder: "agent-other", lease_id: "new-lease-id" }]]);
  const drop = oldObject(live);
  for (const query of ["?lease_id=old-lease-id", "?lease_id=old-lease-id&reason=cleanup"]) {
    const late = await drop(query);
    assert.equal(live.get(KEY)?.lease_id, "new-lease-id", "the newer lease stays");
    // Not 404 not_found: `coor` reads that as "the lease is gone". It sends a 503 again.
    assert.deepEqual([late.status, late.body.error.code], [503, "unavailable"]);
  }
});

test("a release with no lease_id works on an object of an older version", async () => {
  const live = new Map([[KEY, { key: KEY, holder: "m5-worker-1", lease_id: "new-lease-id" }]]);
  const drop = oldObject(live);
  assert.equal((await drop("")).status, 200);
  assert.equal(live.size, 0);
  assert.equal((await drop("")).status, 404, "no live lease: the answer of the object");
});
