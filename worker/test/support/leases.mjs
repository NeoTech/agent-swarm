// Test support: check lease objects against schema/message.schema.json, and judge lease liveness by the broker clock only (docs/protocol.md; issue #219).

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { heartbeat } from "./broker.mjs";

const schema = JSON.parse(await readFile(new URL("../../../schema/message.schema.json", import.meta.url), "utf8"));
const LEASE = schema.$defs.lease;

/** Check a lease object against schema/message.schema.json. */
export function checkLease(info, what) {
  for (const field of LEASE.required) assert.ok(field in info, `${what}: ${field}`);
  for (const [field, value] of Object.entries(info)) {
    const rule = LEASE.properties[field];
    assert.ok(rule !== undefined, `${what}: unknown field ${field}`);
    if (rule.enum) assert.ok(rule.enum.includes(value), `${what}: ${field}`);
    if (rule.pattern) assert.match(value, new RegExp(rule.pattern, "u"), `${what}: ${field}`);
  }
  assert.ok(!Number.isNaN(Date.parse(info.expires_at)), what);
  assert.equal(new Date(info.taken_at).toISOString(), info.taken_at, what);
  if (info.kind === "review") {
    assert.equal(Date.parse(info.hard_limit) - Date.parse(info.taken_at), 90 * 60_000, what);
    assert.ok(Date.parse(info.expires_at) <= Date.parse(info.hard_limit), what);
  } else assert.equal(info.hard_limit, null, what);
}

/**
 * Send heartbeats for the holder of `held` (the answer of its take), one after
 * the other, until the broker clock is at `untilMs` or the lease ends.
 *
 * Each answer is judged by the broker clock of that answer (`now`), never by
 * the test clock. So a slow runner cannot make the check fail falsely:
 * - while the lease is in the answer, its expiry is min(now + ttl, hard limit);
 * - the lease leaves the answer only when `now` is at or after its last expiry;
 * - a lease in the answer is live by the broker clock: `now` is before its
 *   last expiry and before its new expiry, so a heartbeat cannot bring back
 *   an expired lease and a lease cannot stay after its hard limit.
 *
 * Returns `{ live, lease, now }`: `live` is false when the lease ended (a
 * runner that stalled longer than the limit, or the hard limit), and `lease`
 * is the last renewed lease. Fails after `timeoutMs` of test time, so a lease
 * that never ends cannot hang a test. The deadline only ends the wait: it is
 * not a verdict on the lease.
 */
export async function keepAlive(mf, held, { base, ttlMs, untilMs = Infinity, pauseMs = 50, timeoutMs = 30_000 }) {
  const limit = held.hard_limit === null ? Infinity : Date.parse(held.hard_limit);
  assert.equal(
    Date.parse(held.expires_at),
    Math.min(Date.parse(held.taken_at) + ttlMs, limit),
    "the limit at the take",
  );
  const deadline = Date.now() + timeoutMs;
  let last = held;
  for (;;) {
    const started = Date.now();
    const beat = await heartbeat(mf, held.holder, { base });
    assert.equal(beat.status, 200, JSON.stringify(beat.body));
    const now = Date.parse(beat.body.now);
    const lease = beat.body.leases.find((item) => item.lease_id === held.lease_id);
    if (lease === undefined) {
      assert.ok(now >= Date.parse(last.expires_at), `${held.key} ended at ${beat.body.now}, before ${last.expires_at}`);
      return { live: false, lease: last, now };
    }
    assert.ok(now < Date.parse(last.expires_at), `${held.key} is live at ${beat.body.now}, after ${last.expires_at}`);
    const hard = lease.hard_limit === null ? Infinity : Date.parse(lease.hard_limit);
    assert.equal(
      Date.parse(lease.expires_at),
      Math.min(now + ttlMs, hard),
      "the heartbeat renews from the broker clock",
    );
    assert.ok(now < Date.parse(lease.expires_at), `${held.key} is live at ${beat.body.now}, at its expiry`);
    last = lease;
    if (now >= untilMs) return { live: true, lease, now };
    if (started >= deadline)
      assert.fail(`timeout after ${timeoutMs} ms: ${held.key} is still live at ${beat.body.now}`);
    // Only a pace for the request rate. The verdict does not depend on it.
    await new Promise((resolve) => setTimeout(resolve, pauseMs));
  }
}
