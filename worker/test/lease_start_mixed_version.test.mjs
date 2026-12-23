// Tests of a take with the start fields of NeoTech/agent-swarm#589 during a deployment: the new Worker calls a channel object of an older version, which ignores `start_within_s` and `started`. The object is a stand-in with the lease routes of that version (docs/protocol.md, section 7).

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import worker from "../dist/index.js";
import { leaseAnswer } from "../dist/channel_lease.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { MessageLog } from "../dist/log.js";
import { auth } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";

const KEY = "file:pr/42";
const ROUTE = "http://localhost/v1/channels/NeoTech/mixed/leases";

const notFound = (message) => Response.json({ error: { code: "not_found", message } }, { status: 404 });

/** An object of an older version: `/lease/take` takes the key with the fields of that version only, and an unknown route gets 404. */
function oldObject(live) {
  const stub = {
    async fetch(url, init) {
      if (new URL(url).pathname !== "/lease/take") return notFound("unknown route");
      const { key, kind, pr } = JSON.parse(init.body);
      if (live.has(key)) return Response.json({ error: { code: "lease_held", message: "held" } }, { status: 409 });
      const lease = { key, kind, pr, holder: "m5-worker-1", lease_id: randomUUID() };
      live.set(key, lease);
      return Response.json(lease, { status: 201 });
    },
  };
  const env = { COOR_DEV_AUTH: "insecure-local", CHANNEL: { idFromName: (name) => name, get: () => stub } };
  return async (body) => {
    const request = new Request(ROUTE, {
      method: "POST",
      headers: { ...auth(), "content-type": "application/json" },
      body: JSON.stringify(body),
    });
    const answer = await worker.fetch(request, env);
    return { status: answer.status, body: await answer.json() };
  };
}

test("an object of an older version makes no lease for a confirmation and no take with no limit", async () => {
  const live = new Map();
  const take = oldObject(live);
  const body = { key: KEY, kind: "file", pr: 42 };
  for (const extra of [{ started: true }, { start_within_s: 600 }]) {
    const answer = await take({ ...body, ...extra });
    // Not 201: a confirmation on a free key is no new lease, and a timed take must not lose its limit.
    // Not 404 not_found: `coor` reads that as "the take ended". It sends a 503 again.
    assert.deepEqual([answer.status, answer.body.error?.code], [503, "unavailable"], JSON.stringify(extra));
    assert.equal(live.size, 0, "the older object took nothing");
  }
});

test("a take with no start field works on an object of an older version", async () => {
  const live = new Map();
  const take = oldObject(live);
  assert.equal((await take({ key: KEY, kind: "file", pr: 42 })).status, 201);
  assert.equal(live.get(KEY)?.pr, 42);
});

test("the new object takes the start fields only on their own route", () => {
  const db = storage();
  const log = new MessageLog(db);
  const parts = { storage: db, log, desk: new LeaseDesk(db, log, { ttlMs: 900_000, reviewLimitMs: 5_400_000 }) };
  const caller = { agent: "agent-a", role: "agent", limits: null };
  const answer = (path, extra) =>
    leaseAnswer(
      parts,
      path,
      { channel: "NeoTech/mixed", key: KEY, kind: "file", modules: [], pr: 42, ...extra },
      caller,
      0,
    );
  assert.equal(answer("/lease/take", { startWithinMs: 600_000 }), null, "the plain route refuses a start field");
  assert.equal(answer("/lease/take/start", {}), null, "the start route needs a start field");
  assert.equal(answer("/lease/take/start", { startWithinMs: 600_000 }).status, 201);
});
