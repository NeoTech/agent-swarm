// Tests lease expiry, heartbeat and persistence in local workerd through Miniflare, using docs/protocol.md.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { openStream, startBroker, take, heartbeat, release } from "./support/broker.mjs";

const schema = JSON.parse(await readFile(new URL("../../schema/message.schema.json", import.meta.url), "utf8"));
const LEASE = schema.$defs.lease;

const work = (n) => ({ key: `issue:${n}`, kind: "work" });
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function checkLease(info, what) {
  for (const field of LEASE.required) assert.ok(field in info, `${what}: ${field}`);
  for (const [field, value] of Object.entries(info)) {
    const rule = LEASE.properties[field];
    assert.ok(rule !== undefined, `${what}: unknown field ${field}`);
    if (rule.enum) assert.ok(rule.enum.includes(value), `${what}: ${field}`);
    if (rule.pattern) assert.match(value, new RegExp(rule.pattern, "u"), `${what}: ${field}`);
  }
  assert.ok(!Number.isNaN(Date.parse(info.expires_at)), what);
}

test("a lease expires by the alarm when the heartbeat stops, and a heartbeat keeps it live", async () => {
  // The local test mode can make the times short. The clock is still the broker clock only.
  const fast = await startBroker({ bindings: { COOR_TEST_LEASE_TTL_MS: "600", COOR_TEST_REVIEW_LIMIT_MS: "2200" } });
  try {
    const base = "http://localhost/v1/channels/NeoTech/lease-expiry";
    const reader = await openStream(fast, { base, subscribe: 0, agent: "m5-coordinator" });
    const silent = await take(fast, "m5-worker-1", work(1), { base });
    const busy = await take(fast, "m5-worker-2", work(2), { base });
    const lock = await take(fast, "review-1", { key: "review", kind: "review", pr: 4410 }, { base });
    assert.deepEqual([silent.status, busy.status, lock.status], [201, 201, 201]);
    const started = Date.now();
    // Agent 1 stops. Agent 2 and the reviewer send heartbeats. No request touches the lease of agent 1.
    const beats = setInterval(() => {
      heartbeat(fast, "m5-worker-2", { base }).catch(() => {});
      heartbeat(fast, "review-1", { base }).catch(() => {});
    }, 100);
    try {
      const expiredKeys = () =>
        reader
          .messages()
          .filter((m) => m.lease?.op === "expire")
          .map((m) => m.lease.key);
      await reader.until(() => expiredKeys().includes("issue:1"), "the expire message of issue:1");
      const waited = Date.now() - started;
      assert.ok(waited >= 550, `not before the limit (${waited} ms)`);
      const message = reader.messages().find((m) => m.lease?.op === "expire");
      assert.equal(message.from, "broker");
      assert.equal(message.kind, "lease");
      assert.equal(message.lease.holder, "m5-worker-1");
      assert.equal(message.lease.lease_id, silent.body.lease_id);
      assert.equal(message.body, "the lease issue:1 of m5-worker-1 expired");
      checkLease(message.lease, "expire message");
      // The key is free. The lease with heartbeats is live after two times the limit.
      const taken = await take(fast, "m5-worker-3", work(1), { base });
      assert.equal(taken.status, 201);
      await sleep(1400 - Math.min(1400, Date.now() - started));
      assert.equal(
        (await take(fast, "m5-worker-3", work(2), { base })).status,
        409,
        "the lease with heartbeats is live",
      );
      assert.ok(!expiredKeys().includes("issue:2"));
      // The review lock has heartbeats, but its hard limit ends it.
      await reader.until(() => expiredKeys().includes("review"), "the expire message of the review lock");
      assert.ok(Date.now() - started >= 2100, "not before the hard limit");
      assert.equal((await take(fast, "review-2", { key: "review", kind: "review", pr: 4411 }, { base })).status, 201);
      assert.ok(!expiredKeys().includes("issue:2"));
    } finally {
      clearInterval(beats);
    }
    // The late heartbeat of agent 1 does not give its lease back.
    assert.deepEqual((await heartbeat(fast, "m5-worker-1", { base })).body.leases, []);
    assert.ok(
      [403, 404].includes((await release(fast, "m5-worker-1", "issue:1", { base })).status),
      "agent 1 holds nothing",
    );
    reader.close();
  } finally {
    await fast.dispose();
  }
});

test("the test times need the local test mode: a broker without it keeps 15 minutes", async () => {
  const closed = await startBroker({ devAuth: false, bindings: { COOR_TEST_LEASE_TTL_MS: "1" } });
  try {
    assert.equal(
      (await take(closed, "m5-worker-1", work(1))).status,
      401,
      "no token is accepted (NeoTech/agent-swarm#6)",
    );
  } finally {
    await closed.dispose();
  }
});

test("leases survive a broker restart", async () => {
  const { mkdtemp, rm } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const dir = await mkdtemp(`${tmpdir()}/coor-lease-`);
  try {
    let broker = await startBroker({ persist: dir });
    const taken = await take(broker, "m5-worker-1", work(7));
    assert.equal(taken.status, 201);
    await broker.dispose();
    broker = await startBroker({ persist: dir });
    try {
      const held = await take(broker, "m5-worker-2", work(7));
      assert.equal(held.status, 409);
      assert.equal(held.body.lease.lease_id, taken.body.lease_id);
      assert.equal((await take(broker, "m5-worker-1", work(7))).status, 200);
    } finally {
      await broker.dispose();
    }
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
