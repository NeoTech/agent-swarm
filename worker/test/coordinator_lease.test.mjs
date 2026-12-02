// The coordinator lease `coordinator:main` (NeoTech/agent-swarm#192) and the merge hold (NeoTech/agent-swarm#189): race, failover, hold rights and refusals, in local workerd through Miniflare. No Cloudflare account and no GitHub.

import assert from "node:assert/strict";
import { test } from "node:test";
import {
  BASE,
  auth,
  heartbeat,
  listLeases,
  next,
  release,
  replay,
  send,
  startBroker,
  take,
} from "./support/broker.mjs";
import { keepAlive } from "./support/leases.mjs";
import { issueToken, startTokenBroker } from "./support/tokens.mjs";
import { waitFor } from "./support/wait.mjs";

const HEAD = "a".repeat(40);
const LEASE = { key: "coordinator:main", kind: "coordinator" };
let count = 0;
/** A new channel for each test, so that no test sees the state of another. */
const channel = (name = "coord") => BASE.replace("NeoTech/Camcraft", `example/${name}-${++count}`);

/** One queue call as `agent` with `role` (the local test identity). */
async function queue(mf, base, body, agent, role = "worker") {
  const response = await mf.dispatchFetch(`${base}/queue`, {
    method: "POST",
    headers: { ...auth(`${agent}:${role}`), "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  return { status: response.status, body: await response.json() };
}
const hold = (mf, base, agent, value, role = "worker", extra = {}) =>
  queue(mf, base, { op: "hold", kind: "merge", hold: value, reason: "cut v1", ...extra }, agent, role);
const holdState = async (mf, base) =>
  (await queue(mf, base, { op: "list", kind: "merge" }, "reader-1", "reader")).body.hold;

async function broker(t, bindings = {}) {
  const mf = await startBroker({ bindings });
  t.after(() => mf.dispose());
  return mf;
}

test("two workers race for coordinator:main: exactly one wins, the other gets lease_held", async (t) => {
  const mf = await broker(t);
  const base = channel("race");
  const agents = ["fleet-a", "fleet-b", "fleet-c", "fleet-d"];
  const answers = await Promise.all(agents.map((agent) => take(mf, agent, LEASE, { base })));
  const won = answers.filter((answer) => answer.status === 201);
  assert.equal(won.length, 1, JSON.stringify(answers));
  for (const lost of answers.filter((answer) => answer.status !== 201)) {
    assert.equal(lost.status, 409);
    assert.equal(lost.body.error.code, "lease_held");
    assert.equal(lost.body.lease.holder, won[0].body.holder);
  }
  assert.equal(won[0].body.kind, "coordinator");
  assert.equal(won[0].body.hard_limit, null, "the heartbeat keeps the coordinator lease; it has no hard limit");
  const listed = await listLeases(mf, "fleet-a", { base });
  assert.deepEqual(
    listed.body.leases.map((lease) => [lease.key, lease.holder]),
    [["coordinator:main", won[0].body.holder]],
  );
  // One key for the channel: no other coordinator key exists, so a loser cannot pick a free one.
  for (const key of ["coordinator:release/v1", "coordinator:x"])
    assert.equal((await take(mf, "fleet-b", { key, kind: "coordinator" }, { base })).status, 400, key);
});

test("the coordinator lease has its own kind: a bad key or a different kind is refused", async (t) => {
  const mf = await broker(t);
  const base = channel("kinds");
  for (const body of [
    { key: "coordinator:main", kind: "work" },
    { key: "issue:1", kind: "coordinator" },
    { key: "coordinator:", kind: "coordinator" },
    { key: "coordinator:../main", kind: "coordinator" },
    { key: "coordinator:x", kind: "coordinator" },
    { key: "coordinator:release/v1", kind: "coordinator" },
    { key: "coordinator:main", kind: "coordinator", modules: ["src"] },
    { key: "coordinator:main", kind: "coordinator", pr: 3 },
  ])
    assert.equal((await take(mf, "fleet-a", body, { base })).status, 400, JSON.stringify(body));
  // A reader cannot take a lease, so it cannot become the coordinator.
  assert.equal((await take(mf, "reader-1:reader", LEASE, { base })).status, 403);
});

test("failover: when the holder stops its heartbeat, the lease expires and the next worker takes it", async (t) => {
  const mf = await broker(t, { COOR_TEST_LEASE_TTL_MS: "600" });
  const base = channel("failover");
  // While fleet-a sends heartbeats, fleet-b cannot take the lease. Each verdict uses the broker
  // clock: a runner that stalls longer than the limit costs one more attempt, not a failure (issue #219).
  for (let attempt = 1; ; attempt++) {
    const held = await take(mf, "fleet-a", LEASE, { base });
    assert.equal(held.status, 201, JSON.stringify(held.body));
    const kept = await keepAlive(mf, held.body, { base, ttlMs: 600, untilMs: Date.parse(held.body.taken_at) + 1200 });
    if (kept.live) {
      const refused = await take(mf, "fleet-b", LEASE, { base });
      if (refused.status === 409) {
        assert.equal(refused.body.lease.lease_id, held.body.lease_id);
        break;
      }
      assert.equal(refused.status, 201, JSON.stringify(refused.body));
      assert.ok(Date.parse(refused.body.taken_at) >= Date.parse(kept.lease.expires_at), "two holders of one lease");
      // A second stall can end the lease of fleet-b before the release: then there is nothing to release.
      const freed = await release(mf, "fleet-b", LEASE.key, { base });
      assert.ok([200, 404].includes(freed.status), JSON.stringify(freed.body));
    }
    assert.ok(attempt < 5, "the runner stalled longer than 600 ms in each of 5 attempts");
  }
  // fleet-a stops. The broker clock ends the lease; fleet-b takes it.
  const answer = await waitFor(async () => {
    const tried = await take(mf, "fleet-b", LEASE, { base });
    assert.ok([201, 409].includes(tried.status), JSON.stringify(tried.body));
    return tried.status === 201 ? tried : null;
  }, "fleet-b takes coordinator:main after the expiry");
  assert.equal(answer.body.holder, "fleet-b");
  const log = await replay(mf, "", { base });
  assert.ok(log.body.messages.some((m) => m.lease?.op === "expire" && m.lease.key === "coordinator:main"));
  // The old holder lost the powers with the lease.
  assert.equal((await hold(mf, base, "fleet-a", true)).status, 403);
  // The new holder has them. Its lease has a 600 ms limit, so a refusal is a verdict only while the
  // broker clock says the lease is live; after a stall, fleet-b renews (or takes again) and tries again.
  for (let attempt = 1; ; attempt++) {
    const own = await take(mf, "fleet-b", LEASE, { base });
    assert.ok([200, 201].includes(own.status), JSON.stringify(own.body));
    const set = await hold(mf, base, "fleet-b", true);
    if (set.status === 200) break;
    assert.equal(set.status, 403, JSON.stringify(set.body));
    // The refusal is correct only if the lease ended: the broker no longer has it, and its clock is past the expiry.
    const beat = await heartbeat(mf, "fleet-b", { base });
    assert.ok(
      !beat.body.leases.some((lease) => lease.lease_id === own.body.lease_id),
      "the holder was refused, but its lease is live",
    );
    assert.ok(
      Date.parse(beat.body.now) >= Date.parse(own.body.expires_at),
      `the holder was refused at ${beat.body.now}, before its expiry ${own.body.expires_at}`,
    );
    assert.ok(attempt < 5, "the runner stalled longer than 600 ms in each of 5 attempts");
  }
});

test("a hold set by one holder is cleared by the next holder or by an admin", async (t) => {
  const mf = await broker(t);
  const base = channel("hold");
  assert.equal((await take(mf, "fleet-a", LEASE, { base })).status, 201);
  assert.equal((await hold(mf, base, "fleet-a", true)).status, 200);
  assert.deepEqual(await holdState(mf, base), { hold: true, reason: "cut v1" });
  // The hold stays when its setter releases the lease: a hold is not lost with a coordinator.
  assert.equal((await release(mf, "fleet-a", "coordinator:main", { base })).status, 200);
  assert.deepEqual(await holdState(mf, base), { hold: true, reason: "cut v1" });
  // The next holder clears it.
  assert.equal((await take(mf, "fleet-b", LEASE, { base })).status, 201);
  const cleared = await hold(mf, base, "fleet-b", false);
  assert.equal(cleared.status, 200);
  // The answer of a clear is an object, as the answer of list: `coor queue` refuses a JSON null.
  assert.deepEqual(cleared.body, { hold: false });
  assert.deepEqual(await holdState(mf, base), { hold: false });
  // The holder sets it again, and an admin with no lease clears it (the override).
  assert.equal((await hold(mf, base, "fleet-b", true)).status, 200);
  assert.equal((await hold(mf, base, "boss", false, "admin")).status, 200);
  assert.deepEqual(await holdState(mf, base), { hold: false });
  // The channel log and the audit name the actor of each change.
  const events = (await replay(mf, "", { base })).body.messages.filter((m) => m.event === "merge_hold");
  assert.deepEqual(
    events.map((m) => JSON.parse(m.body).actor),
    ["dev:fleet-a", "dev:fleet-b", "dev:fleet-b", "dev:boss"],
  );
  const audit = await mf.dispatchFetch(`${base}/audit?op=merge_hold`, { headers: auth("boss:admin") });
  assert.equal(audit.status, 200);
  const lines = (await audit.json()).entries.map((entry) => [entry.who, entry.target]).reverse();
  assert.deepEqual(lines, [
    ["dev:fleet-a", "hold on as holder of coordinator:main"],
    ["dev:fleet-b", "hold off as holder of coordinator:main"],
    ["dev:fleet-b", "hold on as holder of coordinator:main"],
    ["dev:boss", "hold off as admin"],
  ]);
});

test("403 for the coordinator powers without the lease; the lease gives no admin power", async (t) => {
  const mf = await broker(t);
  const base = channel("forbidden");
  // No lease: a worker cannot set or clear a hold.
  for (const value of [true, false]) {
    const answer = await hold(mf, base, "fleet-a", value);
    assert.equal(answer.status, 403);
    assert.equal(answer.body.error.code, "forbidden");
    assert.match(answer.body.error.message, /coordinator:main/);
  }
  // A reader and a sender cannot, also not with a base.
  assert.equal((await hold(mf, base, "reader-1", true, "reader")).status, 403);
  assert.equal((await hold(mf, base, "sender-1", true, "sender")).status, 403);
  assert.equal((await take(mf, "fleet-a", LEASE, { base })).status, 201);
  // The hold is channel-wide: the request names no base.
  assert.equal((await hold(mf, base, "fleet-a", true, "worker", { base: "main" })).status, 400);
  assert.equal((await hold(mf, base, "fleet-a", true)).status, 200);
  // A different worker still has no right while fleet-a holds the lease.
  assert.equal((await hold(mf, base, "fleet-b", false)).status, 403);
  // Forced release of a different agent and the fix-hold priority stay admin only.
  assert.equal((await take(mf, "fleet-b", { key: "issue:7", kind: "work" }, { base })).status, 201);
  const forced = await release(mf, "fleet-a", "issue:7", { base, reason: "stuck" });
  assert.equal(forced.status, 403);
  assert.equal(forced.body.error.code, "not_holder");
  assert.equal(
    (await queue(mf, base, { op: "enqueue", kind: "merge", pr: 1, head: HEAD, base: "main" }, "fleet-b")).status,
    201,
  );
  const priority = {
    op: "priority",
    kind: "merge",
    pr: 1,
    head: HEAD,
    base: "main",
    priority: "fix-hold",
    reason: "x",
  };
  assert.equal((await queue(mf, base, priority, "fleet-a")).status, 403);
  const rules = { op: "rules", kind: "review", review_limit: 3, reason: "more" };
  assert.equal((await queue(mf, base, rules, "fleet-a")).status, 403);
  // An admin takes the lease away; then the old holder has no power.
  const taken = await release(mf, "boss:admin", "coordinator:main", { base, reason: "rotate" });
  assert.equal(taken.status, 200, JSON.stringify(taken.body));
  assert.equal((await hold(mf, base, "fleet-a", false)).status, 403);
});

test("compatibility: a token with the role coordinator keeps the hold right without the lease", async (t) => {
  const mf = await broker(t);
  const base = channel("compat");
  assert.equal((await hold(mf, base, "old-lead", true, "coordinator")).status, 200);
  assert.equal((await take(mf, "fleet-a", LEASE, { base })).status, 201);
  assert.equal((await hold(mf, base, "old-lead", false, "coordinator")).status, 200);
});

test("a held merge queue gives no merge lease until the next coordinator clears the hold", async (t) => {
  const mf = await broker(t);
  const base = channel("queue");
  assert.equal((await take(mf, "fleet-a", LEASE, { base })).status, 201);
  assert.equal((await hold(mf, base, "fleet-a", true)).status, 200);
  assert.equal(
    (await queue(mf, base, { op: "enqueue", kind: "merge", pr: 2, head: HEAD, base: "main" }, "w-1")).status,
    201,
  );
  const held = await queue(mf, base, { op: "next", kind: "merge", base: "main" }, "w-1");
  assert.equal(held.status, 409);
  assert.equal(held.body.error.code, "merge_hold");
  assert.equal((await release(mf, "fleet-a", "coordinator:main", { base })).status, 200);
  assert.equal((await take(mf, "fleet-b", LEASE, { base })).status, 201);
  assert.equal((await hold(mf, base, "fleet-b", false)).status, 200);
  assert.equal((await queue(mf, base, { op: "next", kind: "merge", base: "main" }, "w-1")).status, 201);
});

test("the holder of coordinator:main sends typed orders; without the lease a worker cannot", async (t) => {
  const mf = await broker(t);
  const base = channel("orders");
  const order = (agent) =>
    send(
      mf,
      { kind: "command", command: { cmd: "hold", args: ["merge"] }, body: "HOLD merge", to: "all" },
      { agent, base },
    );
  const before = await order("fleet-a");
  assert.equal(before.status, 403);
  assert.equal((await before.json()).error.code, "forbidden");
  assert.equal((await take(mf, "fleet-a", LEASE, { base })).status, 201);
  const sent = await order("fleet-a");
  assert.ok(sent.status >= 200 && sent.status < 300, await sent.text());
  assert.equal((await order("fleet-b")).status, 403);
  assert.equal((await release(mf, "fleet-a", "coordinator:main", { base })).status, 200);
  assert.equal((await order("fleet-a")).status, 403);
});

test("B1: a worker cannot get a coordinator power from any other coordinator key while the lead holds coordinator:main", async (t) => {
  const mf = await broker(t);
  const base = channel("rogue");
  assert.equal((await take(mf, "lead", LEASE, { base })).status, 201);
  assert.equal((await hold(mf, base, "lead", true)).status, 200);
  // The rogue cannot take a free coordinator key of its own choice.
  for (const key of ["coordinator:x", "coordinator:release/v1", "coordinator:main2"])
    assert.equal((await take(mf, "rogue", { key, kind: "coordinator" }, { base })).status, 400, key);
  // It cannot clear the hold, with or without a base, and it cannot send a typed command.
  assert.equal((await hold(mf, base, "rogue", false)).status, 403);
  assert.equal((await hold(mf, base, "rogue", false, "worker", { base: "x" })).status, 400);
  const order = await send(
    mf,
    { kind: "command", command: { cmd: "go", args: [] }, body: "GO", to: "all" },
    { agent: "rogue", base },
  );
  assert.equal(order.status, 403);
  // The cut hold is still on: no merge lease passes.
  assert.deepEqual(await holdState(mf, base), { hold: true, reason: "cut v1" });
  assert.equal(
    (await queue(mf, base, { op: "enqueue", kind: "merge", pr: 4, head: HEAD, base: "main" }, "w-1")).status,
    201,
  );
  assert.equal((await queue(mf, base, { op: "next", kind: "merge", base: "main" }, "w-1")).status, 409);
});

test("N2: a sender or reader token with the agent name of the holder gets no coordinator power", async (t) => {
  const mf = await broker(t);
  const base = channel("same-name");
  assert.equal((await take(mf, "fleet-a", LEASE, { base })).status, 201);
  const order = await send(
    mf,
    { kind: "command", command: { cmd: "go", args: [] }, body: "GO", to: "all" },
    { agent: "fleet-a:sender", base },
  );
  assert.equal(order.status, 403);
  assert.equal((await hold(mf, base, "fleet-a", true, "sender")).status, 403);
  assert.equal((await hold(mf, base, "fleet-a", true, "reader")).status, 403);
  // The worker token of the holder has the power.
  assert.equal((await hold(mf, base, "fleet-a", true)).status, 200);
});

test("N3: a hold or a clear without a real reason is refused and changes nothing", async (t) => {
  const mf = await broker(t);
  const base = channel("reason");
  assert.equal((await take(mf, "fleet-a", LEASE, { base })).status, 201);
  for (const reason of ["", "   ", undefined]) {
    const body = { op: "hold", kind: "merge", hold: true, ...(reason === undefined ? {} : { reason }) };
    assert.equal((await queue(mf, base, body, "fleet-a")).status, 400, JSON.stringify(reason));
  }
  assert.deepEqual(await holdState(mf, base), { hold: false });
});

test("N1: the coordinator lease does not count against the token lease limit", async () => {
  const { mf, secret } = await startTokenBroker();
  try {
    const base = channel("limit");
    const one = await issueToken(mf, secret, "lead-1", "worker", { limits: { leases: 1 } }, { base });
    const call = async (body) => {
      const response = await mf.dispatchFetch(`${base}/queue`, {
        method: "POST",
        headers: { Authorization: `Bearer ${one.token}`, "Content-Type": "application/json" },
        body: JSON.stringify(body),
      });
      return { status: response.status, body: await response.json() };
    };
    assert.equal((await take(mf, undefined, LEASE, { token: one.token, base })).status, 201);
    // The coordinator still takes one issue lease.
    assert.equal((await take(mf, undefined, { key: "issue:7", kind: "work" }, { token: one.token, base })).status, 201);
    // The limit still holds for the other leases.
    const second = await take(mf, undefined, { key: "issue:8", kind: "work" }, { token: one.token, base });
    assert.equal(second.status, 409);
    assert.equal(second.body.error.code, "lease_limit");
    // The dispatcher and the merge queue see the same count.
    assert.equal((await release(mf, undefined, "issue:7", { token: one.token, base })).status, 200);
    const picked = await next(
      mf,
      undefined,
      { candidates: [{ issue: 9, lane: "bug" }], limits: {}, used: {} },
      { token: one.token, base },
    );
    assert.equal(picked.status, 201, JSON.stringify(picked.body));
    assert.equal((await release(mf, undefined, "issue:9", { token: one.token, base })).status, 200);
    assert.equal((await call({ op: "enqueue", kind: "merge", pr: 5, head: HEAD, base: "main" })).status, 201);
    const merge = await call({ op: "next", kind: "merge", base: "main" });
    assert.equal(merge.status, 201, JSON.stringify(merge.body));
  } finally {
    await mf.dispose();
  }
});
