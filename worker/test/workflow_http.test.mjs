// Queue integration tests without GitHub facts in local workerd; Cloudflare Durable Objects API and issue #96.

import assert from "node:assert/strict";
import { test } from "node:test";
import { BASE, auth, listLeases, release, replay, startBroker, take } from "./support/broker.mjs";

const REPO = "example/queue";
const BASE_URL = BASE.replace("NeoTech/Camcraft", REPO);
const HEAD = "a".repeat(40);
const MOVED = "b".repeat(40);

async function fixture(t) {
  const requests = [];
  const mf = await startBroker({
    outboundService(request) {
      requests.push(new URL(request.url).pathname);
      return new Response(null, { status: 503 });
    },
  });
  t.after(() => mf.dispose());
  t.after(() => assert.deepEqual(requests, [], "queue operations must make no outbound request"));
  async function call(body, agent = "agent-a", role = "worker", base = BASE_URL) {
    const response = await mf.dispatchFetch(`${base}/queue`, {
      method: "POST",
      headers: { ...auth(`${agent}:${role}`), "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    return { status: response.status, body: await response.json() };
  }
  const enqueue = (pr, agent = "agent-a", kind = "review") =>
    call({ op: "enqueue", kind, pr, head: HEAD, base: "main", ...(kind === "review" ? { host: agent } : {}) }, agent);
  const next = (pr, agent = "agent-a", kind = "review") =>
    call({ op: "next", kind, pr, head: HEAD, base: "main" }, agent);
  const identity = (entry, op = "check") => ({
    op,
    kind: entry.kind,
    pr: entry.pr,
    head: entry.head,
    base: entry.base,
    lease_id: entry.lease_id,
  });
  return { mf, call, enqueue, next, identity };
}
function good(answer) {
  assert.ok(answer.status >= 200 && answer.status < 300, JSON.stringify(answer.body));
  return answer.body;
}

test("HTTP review queue runs two reviews, fences ownership and excludes the legacy lock", async (t) => {
  const f = await fixture(t);
  const queued = good(await f.enqueue(1));
  assert.equal(queued.state, "reserved");
  const first = good(await f.next(1));
  good(await f.enqueue(2, "agent-b"));
  const second = good(await f.next(2, "agent-b"));
  good(await f.enqueue(3, "agent-c"));
  assert.equal((await f.next(3, "agent-c")).status, 409);
  good(await f.call(f.identity(first)));
  assert.equal((await f.call(f.identity(first), "agent-b")).status, 409);
  assert.equal(
    (await take(f.mf, "legacy-agent", { key: "review", kind: "review", pr: 9 }, { base: BASE_URL })).status,
    409,
  );
  good(await f.call(f.identity(first, "release")));
  good(await f.call(f.identity(second), "agent-b"));
  const third = good(await f.next(3, "agent-c"));
  assert.equal(third.pr, 3);
  const listed = await listLeases(f.mf, "agent-a", { base: BASE_URL });
  assert.equal(listed.status, 200);
  assert.ok(listed.body.queue.entries.some((entry) => entry.pr === 3 && entry.state === "active"));
  const log = await replay(f.mf, "", { base: BASE_URL });
  assert.ok(
    log.body.messages.some(
      (event) => event.kind === "event" && event.event === "review_ready" && event.to === "agent-c",
    ),
  );
  const ready = log.body.messages.find((event) => event.event === "review_ready" && event.to === "agent-c");
  const metadata = JSON.parse(ready.body);
  assert.equal(metadata.kind, "review");
  assert.equal(metadata.key, "review:3");
  assert.equal(metadata.pr, 3);
  assert.equal(metadata.head, HEAD);
  assert.equal(metadata.base, "main");
  assert.equal(typeof metadata.reserved_until, "number");
  assert.ok(metadata.reserved_until > Date.parse(ready.ts));
  assert.equal(metadata.lease_id, third.lease_id);
});

test("a live legacy review prevents reservation until the legacy lease ends", async (t) => {
  const f = await fixture(t);
  assert.equal(
    (await take(f.mf, "legacy-agent", { key: "review", kind: "review", pr: 9 }, { base: BASE_URL })).status,
    201,
  );
  const queued = good(await f.enqueue(1));
  assert.equal(queued.state, "waiting");
  assert.equal((await f.next(1)).status, 409);
  assert.equal((await release(f.mf, "legacy-agent", "review", { base: BASE_URL })).status, 200);
  good(await f.call({ op: "list", kind: "review" }));
  assert.equal(good(await f.next(1)).state, "active");
});

test("HTTP merge queue enforces holds, admin priority and one merge for each base", async (t) => {
  const f = await fixture(t);
  good(await f.call({ op: "hold", kind: "merge", hold: true, reason: "main is red" }, "coordinator", "coordinator"));
  good(await f.enqueue(1, "agent-a", "merge"));
  assert.equal((await f.next(1, "agent-a", "merge")).status, 409);
  good(await f.enqueue(2, "agent-b", "merge"));
  const hold = { op: "hold", kind: "merge", hold: true, reason: "release freeze" };
  assert.equal((await f.call(hold)).status, 403);
  good(await f.call(hold, "coordinator", "coordinator"));
  good(await f.enqueue(3, "agent-c", "merge"));
  const priority = {
    op: "priority",
    kind: "merge",
    pr: 3,
    head: HEAD,
    base: "main",
    priority: "fix-hold",
    reason: "repair release",
  };
  assert.equal((await f.call(priority)).status, 403);
  // A channel-admin manages tokens only. It cannot lift a hold or change queue limits.
  assert.equal((await f.call(priority, "team-admin", "channel-admin")).status, 403);
  const rules = { op: "rules", kind: "review", review_limit: 32, reason: "capacity" };
  assert.equal((await f.call(rules, "team-admin", "channel-admin")).status, 403);
  assert.equal((await f.call({ op: "next", kind: "merge", base: "main" })).status, 409);
  good(await f.call(priority, "admin", "admin"));
  const chosen = good(await f.call({ op: "next", kind: "merge", base: "main" }, "merger"));
  assert.equal(chosen.pr, 3);
  assert.equal((await f.call(f.identity(chosen), "agent-c")).status, 409);
  good(await f.call(f.identity(chosen), "merger"));
});

test("queue channels are independent and roles remain enforced", async (t) => {
  const f = await fixture(t);
  good(await f.enqueue(1));
  const body = { op: "enqueue", kind: "review", pr: 1, head: HEAD, base: "main", host: "host" };
  assert.equal((await f.call(body, "reader", "reader")).status, 403);
  assert.equal((await f.call({ ...body, priority: "fix-hold" })).status, 400);
  good(await f.call(body, "agent-a", "worker", BASE_URL.replace(REPO, "example/other")));
  assert.equal(good(await f.call({ op: "list", kind: "review" })).entries.length, 1);
});

test("merge next cannot skip the first entry or accept a wrong supplied head", async (t) => {
  const f = await fixture(t);
  good(await f.enqueue(1, "agent-a", "merge"));
  good(await f.enqueue(2, "agent-b", "merge"));
  assert.equal((await f.next(2, "merger", "merge")).status, 409);
  assert.equal((await f.call({ op: "next", kind: "merge", pr: 1, head: MOVED, base: "main" }, "merger")).status, 409);
  const first = good(await f.next(1, "merger", "merge"));
  assert.equal(first.pr, 1);
  assert.equal((await f.call({ op: "next", kind: "merge", pr: 1, head: MOVED, base: "main" }, "merger")).status, 409);
});

test("a full queue refuses more entries and can free capacity", async (t) => {
  const f = await fixture(t);
  const rules = { op: "rules", kind: "review", review_queue_max: 10, reason: "capacity" };
  assert.equal((await f.call(rules)).status, 403, "a worker cannot change the limits");
  good(await f.call(rules, "admin-a", "admin"));
  for (let pr = 1; pr <= 10; pr++) good(await f.enqueue(pr));
  const full = await f.enqueue(11);
  assert.equal(full.status, 413);
  assert.equal(full.body.error.code, "queue_full");
  const listed = good(await f.call({ op: "list", kind: "review" }));
  assert.equal(listed.entries.length, 10);
  // A full review queue does not refuse a merge (#334).
  good(await f.enqueue(1, "agent-a", "merge"));
  good(await f.call({ op: "cancel", kind: "review", pr: 10, head: HEAD, base: "main" }));
  good(await f.enqueue(11));
  const lease = good(await f.next(1));
  good(await f.call(f.identity(lease)));
});

test("only an admin token cancels the queue entry of a different agent (#334)", async (t) => {
  const f = await fixture(t);
  good(await f.enqueue(7, "agent-b", "merge"));
  const cancel = { op: "cancel", kind: "merge", pr: 7, head: HEAD, base: "main", agent: "agent-b", reason: "stopped" };
  for (const role of ["worker", "coordinator", "channel-admin"])
    assert.equal((await f.call(cancel, "agent-c", role)).status, 403, role);
  const answer = good(await f.call(cancel, "admin-a", "admin"));
  assert.equal(answer.agent, "agent-b");
  assert.equal(good(await f.call({ op: "list", kind: "merge" })).entries.length, 0);
});

test("removed GitHub delivery and issue cache routes return 404", async (t) => {
  const f = await fixture(t);
  const delivery = await f.mf.dispatchFetch("https://broker.test/v1/github/webhook", { method: "POST", body: "{}" });
  assert.equal(delivery.status, 404);
  const issues = await f.mf.dispatchFetch(`${BASE_URL}/github/issues`, { headers: auth("agent-a:worker") });
  assert.equal(issues.status, 404);
});
