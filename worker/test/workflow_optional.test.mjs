// Optional GitHub queue checks for issue #94; local workerd follows the broker queue protocol.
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

test("incomplete App settings do not select agent mode", async (t) => {
  const mf = await startBroker({ bindings: { COOR_GITHUB_REPO: "NeoTech/Camcraft" } });
  t.after(() => mf.dispose());
  const response = await mf.dispatchFetch(`${BASE}/queue`, {
    method: "POST",
    headers: { ...auth("agent-a:worker"), "Content-Type": "application/json" },
    body: JSON.stringify({ op: "enqueue", kind: "merge", pr: 1, head: HEAD, base: "main" }),
  });
  assert.equal(response.status, 503);
  assert.equal((await response.json()).error.code, "github_unavailable");
});

test("removing GitHub checks clears automatic priority but keeps admin overrides", async () => {
  const { storage } = await import("./support/sqlite.mjs");
  const { MessageLog } = await import("../dist/log.js");
  const { WorkflowDesk } = await import("../dist/workflow_desk.js");
  const store = storage();
  const desk = new WorkflowDesk(store, new MessageLog(store));
  const caller = { agent: "agent-a", role: "admin", actor: "agent-a", limits: null };
  const facts = {
    mode: "github",
    pulls: new Map([1, 2].map((pr) => [pr, { head: HEAD, base: "main", open: true, changes: false, fixes: [40] }])),
    holds: [40],
  };
  const run = (input) => desk.run("example/repo", input, caller, Date.now(), facts);
  for (const pr of [1, 2]) good(run({ op: "enqueue", kind: "merge", pr, head: HEAD, base: "main" }));
  good(run({ op: "priority", kind: "merge", pr: 2, head: HEAD, base: "main", priority: "fix-hold", reason: "repair" }));
  facts.mode = "agent";
  facts.pulls.clear();
  facts.holds = [];
  const listed = good(run({ op: "list", kind: "merge" }));
  assert.equal(listed.entries.find((entry) => entry.pr === 1).priority, "normal");
  assert.equal(listed.entries.find((entry) => entry.pr === 2).priority, "fix-hold");
});
