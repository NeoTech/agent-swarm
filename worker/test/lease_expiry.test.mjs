// Local tests of the lease expiry in workerd through Miniflare: the alarm ends a lease without heartbeats, a heartbeat keeps a lease live, and the hard limit ends the review lock. Each verdict uses the broker clock only (issue #219). No Cloudflare account is used.

import { test } from "node:test";
import assert from "node:assert/strict";
import { heartbeat, openStream, release, startBroker, take } from "./support/broker.mjs";
import { checkLease, keepAlive } from "./support/leases.mjs";

const TTL = 600;
const LIMIT = 2200;
/** The most attempts of one check when the runner stalls longer than the limit each time. */
const ATTEMPTS = 5;
let channels = 0;
const channel = () => `http://localhost/v1/channels/NeoTech/expiry-${++channels}`;
const work = (n) => ({ key: `issue:${n}`, kind: "work" });

test("a lease expires by the alarm when the heartbeat stops, and a heartbeat keeps it live", async () => {
  // The local test mode makes the times short. The clock is still the broker clock only. A slow
  // runner makes this test wait longer; it does not change a verdict (issue #219).
  const fast = await startBroker({
    bindings: { COOR_TEST_LEASE_TTL_MS: String(TTL), COOR_TEST_REVIEW_LIMIT_MS: String(LIMIT) },
  });
  try {
    const base = channel();
    const reader = await openStream(fast, { base, subscribe: 0, agent: "m5-coordinator" });
    const expiry = (leaseId) => reader.messages().find((m) => m.lease?.op === "expire" && m.lease.lease_id === leaseId);

    // Agent 1 stops. No request reaches the broker, so only the alarm can end the lease.
    const silent = await take(fast, "m5-worker-1", work(1), { base });
    assert.equal(silent.status, 201);
    assert.equal(Date.parse(silent.body.expires_at) - Date.parse(silent.body.taken_at), TTL, "the limit at the take");
    await reader.until(() => expiry(silent.body.lease_id), "the expire message of issue:1", 15_000);
    const message = expiry(silent.body.lease_id);
    assert.ok(Date.parse(message.ts) >= Date.parse(silent.body.expires_at), "not before the limit");
    assert.equal(message.from, "broker");
    assert.equal(message.kind, "lease");
    assert.equal(message.lease.holder, "m5-worker-1");
    assert.equal(message.body, "the lease issue:1 of m5-worker-1 expired");
    checkLease(message.lease, "expire message");
    assert.equal((await take(fast, "m5-worker-3", work(1), { base })).status, 201, "the key is free");
    // The late heartbeat of agent 1 does not give its lease back.
    assert.deepEqual((await heartbeat(fast, "m5-worker-1", { base })).body.leases, []);
    assert.ok(
      [403, 404].includes((await release(fast, "m5-worker-1", "issue:1", { base })).status),
      "agent 1 holds nothing",
    );

    // Agent 2 sends heartbeats. Its lease is live after two times the limit.
    for (let attempt = 1; ; attempt++) {
      const held = await take(fast, "m5-worker-2", work(100 + attempt), { base });
      assert.equal(held.status, 201);
      const until = Date.parse(held.body.taken_at) + 2 * TTL;
      const kept = await keepAlive(fast, held.body, { base, ttlMs: TTL, untilMs: until });
      if (kept.live) {
        const other = await take(fast, "m5-worker-3", work(100 + attempt), { base });
        if (other.status === 409) {
          assert.equal(other.body.lease.lease_id, held.body.lease_id, "the lease with heartbeats is live");
          // The refusal proves the lease live at the broker. A stall after it can let the alarm end the
          // lease later, so an expire message is a fault only before the expiry in the refusal.
          const ended = expiry(held.body.lease_id);
          assert.ok(
            ended === undefined || Date.parse(ended.ts) >= Date.parse(other.body.lease.expires_at),
            `expired at ${ended?.ts}, before ${other.body.lease.expires_at}`,
          );
          break;
        }
        // Only a stall after the last heartbeat can free the key, and only after its expiry.
        assert.equal(other.status, 201, JSON.stringify(other.body));
        assert.ok(Date.parse(other.body.taken_at) >= Date.parse(kept.lease.expires_at), "two holders of one lease");
      }
      assert.ok(attempt < ATTEMPTS, `the runner stalled longer than ${TTL} ms in each of ${ATTEMPTS} attempts`);
    }

    // The review lock has heartbeats, but its hard limit ends it.
    for (let attempt = 1; ; attempt++) {
      const lock = await take(fast, "review-1", { key: "review", kind: "review", pr: 4410 + attempt }, { base });
      assert.equal(lock.status, 201, JSON.stringify(lock.body));
      const hardLimit = Date.parse(lock.body.hard_limit);
      assert.equal(hardLimit - Date.parse(lock.body.taken_at), LIMIT);
      const ended = await keepAlive(fast, lock.body, { base, ttlMs: TTL });
      assert.equal(ended.live, false);
      await reader.until(() => expiry(lock.body.lease_id), "the expire message of the review lock", 15_000);
      if (Date.parse(ended.lease.expires_at) === hardLimit) {
        // The heartbeats reached the hard limit, and the lock ended there.
        assert.ok(Date.parse(expiry(lock.body.lease_id).ts) >= hardLimit, "not before the hard limit");
        assert.ok(ended.now >= hardLimit);
        break;
      }
      assert.ok(attempt < ATTEMPTS, `the runner stalled longer than ${TTL} ms in each of ${ATTEMPTS} attempts`);
    }
    assert.equal((await take(fast, "review-2", { key: "review", kind: "review", pr: 4499 }, { base })).status, 201);
    reader.close();
  } finally {
    await fast.dispose();
  }
});
