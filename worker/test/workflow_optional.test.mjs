// Queues without GitHub checks for issues #94 and #96; local workerd follows the broker queue protocol.
import assert from "node:assert/strict";
import { test } from "node:test";
import { BASE, auth, startBroker } from "./support/broker.mjs";

const HEAD = "a".repeat(40);
async function fixture(t) {
  let requests = 0;
  const mf = await startBroker({
    outboundService() {
      requests++;
      return new Response(null, { status: 503 });
    },
  });
  t.after(() => mf.dispose());
  const call = async (input, agent = "agent-a", role = "worker") => {
    const response = await mf.dispatchFetch(`${BASE}/queue`, {
      method: "POST",
      headers: { ...auth(`${agent}:${role}`), "Content-Type": "application/json" },
      body: JSON.stringify(input),
    });
    return { status: response.status, body: await response.json() };
  };
  return { call, requests: () => requests };
}
function good(answer) {
  assert.ok(answer.status >= 200 && answer.status < 300, JSON.stringify(answer.body));
  return answer.body;
}
function identity(entry, op = "check") {
  const { kind, pr, head, base, lease_id } = entry;
  return { op, kind, pr, head, base, lease_id };
}

for (const kind of ["review", "merge"]) {
  test(`${kind} queue works without GitHub and fences ownership`, async (t) => {
    const f = await fixture(t);
    const input = { kind, pr: 1, head: HEAD, base: "main", ...(kind === "review" ? { host: "host-a" } : {}) };
    assert.equal((await f.call({ ...input, op: "enqueue" }, "reader", "reader")).status, 403);
    const queued = good(await f.call({ ...input, op: "enqueue" }));
    assert.equal(good(await f.call({ ...input, op: "enqueue" })).id, queued.id);
    const next = { op: "next", kind, pr: 1, head: HEAD, base: "main" };
    const lease = good(await f.call(next));
    assert.equal(lease.state, "active");
    assert.equal(good(await f.call(next)).lease_id, lease.lease_id);
    good(await f.call(identity(lease)));
    assert.equal((await f.call(identity(lease), "agent-b")).status, 409);
    assert.equal((await f.call({ ...identity(lease), head: "b".repeat(40) })).status, 409);
    assert.equal((await f.call({ ...identity(lease), lease_id: "x".repeat(16) })).status, 409);
    assert.equal((await f.call(identity(lease, "release"), "agent-b")).status, 409);
    const listed = good(await f.call({ op: "list", kind }, "reader", "reader"));
    assert.equal(listed.mode, "agent");
    assert.equal(listed.entries.length, 1);
    assert.equal(listed.hold.hold, false);
    good(await f.call(identity(lease, "release")));
    assert.equal((await f.call(identity(lease))).status, 409);
    assert.equal(good(await f.call({ op: "list", kind })).entries.length, 0);
    assert.equal(f.requests(), 0);
  });
}

test("without GitHub, manual holds block merges until a coordinator clears them", async (t) => {
  const f = await fixture(t);
  const input = { kind: "merge", pr: 1, head: HEAD, base: "main" };
  good(await f.call({ ...input, op: "enqueue" }));
  const hold = { op: "hold", kind: "merge", hold: true, reason: "post-merge check" };
  assert.equal((await f.call(hold)).status, 403);
  good(await f.call(hold, "coordinator", "coordinator"));
  const next = { op: "next", kind: "merge", base: "main" };
  assert.equal((await f.call(next)).body.error.code, "merge_hold");
  const listed = good(await f.call({ op: "list", kind: "merge" }));
  assert.equal(listed.mode, "agent");
  assert.equal(listed.hold.hold, true);
  good(await f.call({ ...hold, hold: false }, "coordinator", "coordinator"));
  const lease = good(await f.call(next));
  good(await f.call(hold, "coordinator", "coordinator"));
  assert.equal((await f.call(identity(lease))).body.error.code, "merge_hold");
  good(await f.call(identity(lease, "release")));
  assert.equal(f.requests(), 0);
});

test("leftover App settings are inert and make no GitHub request", async (t) => {
  let requests = 0;
  const mf = await startBroker({
    bindings: { COOR_GITHUB_REPO: "example/repo" },
    outboundService() {
      requests++;
      return new Response(null, { status: 503 });
    },
  });
  t.after(() => mf.dispose());
  const response = await mf.dispatchFetch(`${BASE}/queue`, {
    method: "POST",
    headers: { ...auth("agent-a:worker"), "Content-Type": "application/json" },
    body: JSON.stringify({ op: "enqueue", kind: "merge", pr: 1, head: HEAD, base: "main" }),
  });
  assert.equal(response.status, 201);
  assert.equal(requests, 0);
});
