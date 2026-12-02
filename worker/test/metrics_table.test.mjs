// Durable metric tests from docs/protocol.md with an in-memory SQLite database and a test clock.
import { test } from "node:test";
import assert from "node:assert/strict";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { Metrics } from "../dist/metrics.js";
import { LeaseTable } from "../dist/lease_table.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { MessageLog } from "../dist/log.js";
import { AuditLog } from "../dist/audit.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 10, 30, 10);
const TIMES = { ttlMs: 1000, reviewLimitMs: 5000 };
const work = (key = "issue:86", kind = "work") => ({
  key,
  kind,
  holder: "agent-a",
  modules: [],
  pr: kind === "review" ? 86 : null,
});
function setup() {
  const store = storage();
  const metrics = new Metrics(store);
  let id = 0;
  const leases = new LeaseTable(store, TIMES, () => `id-${++id}`);
  return { store, metrics, leases, workflow: new WorkflowDesk(store, new MessageLog(store)) };
}

test("lifetime counters survive a new instance and current UTC hour counts reset", () => {
  const { store, metrics } = setup();
  metrics.count("lease.take", T0);
  metrics.count("lease.take", T0 + 3_600_000);
  const other = new Metrics(store);
  assert.deepEqual(other.snapshot(T0 + 3_600_000).counters["lease.take"], { total: 2, hour: 1 });
  assert.deepEqual(other.snapshot(T0 + 7_200_000).counters["lease.take"], { total: 2, hour: 0 });
  assert.equal(store.sql.exec("SELECT COUNT(*) AS n FROM metric_counts WHERE hour >= 0").toArray()[0].n, 1);
});

test("lease expiry counts once, uses the expiry clock and records hold time by kind", () => {
  const { metrics, leases } = setup();
  for (const [key, kind] of [
    ["issue:86", "work"],
    ["review", "review"],
    ["issue:87", "research"],
    ["file:a", "file"],
  ])
    leases.take(work(key, kind), T0);
  assert.equal(leases.expire(T0 + 999).length, 0);
  assert.equal(leases.expire(T0 + 4000).length, 4);
  assert.equal(leases.expire(T0 + 4001).length, 0);
  const snapshot = metrics.snapshot(T0 + 4001);
  assert.deepEqual(snapshot.counters["lease.expired"], { total: 4, hour: 4 });
  for (const kind of ["work", "review", "research", "file"]) {
    const histogram = snapshot.histograms[`lease.hold_ms.${kind}`];
    assert.equal(histogram.count, 1);
    assert.equal(histogram.sum, 1000);
    assert.equal(histogram.buckets["1000"], 1);
    assert.equal(histogram.buckets["+Inf"], 1);
  }
});

test("same-holder take renews, next retry takes nothing and heartbeat counts each lease", () => {
  const { metrics, leases } = setup();
  leases.take(work(), T0);
  leases.take(work(), T0 + 100);
  const input = {
    holder: "agent-a",
    candidates: [{ issue: 87, lane: "work" }],
    limits: {},
    used: {},
    nonce: "metrics-next",
  };
  leases.next(input, T0 + 100);
  leases.next(input, T0 + 100);
  leases.heartbeat("agent-a", T0 + 200);
  const snapshot = metrics.snapshot(T0 + 200);
  assert.equal(snapshot.counters["lease.take"].total, 2);
  assert.equal(snapshot.counters["lease.renew"].total, 3);
});

test("metric failure rolls back the lease and the message", () => {
  const { store, metrics } = setup();
  const log = new MessageLog(store);
  const desk = new LeaseDesk(store, log, TIMES, new AuditLog(store));
  store.failOn = "INSERT INTO metric_counts";
  assert.throws(() => desk.take("example/repo", "agent-a", work(), T0));
  assert.equal(log.lastSeq(), 0);
  assert.equal(store.sql.exec("SELECT COUNT(*) AS n FROM leases").toArray()[0].n, 0);
  assert.equal(metrics.snapshot(T0).counters["lease.take"].total, 0);
  desk.take("example/repo", "agent-a", work(), T0);
  store.failOn = "INSERT INTO messages";
  assert.throws(() => desk.release("example/repo", "agent-a", "issue:86", T0 + 500));
  assert.equal(metrics.snapshot(T0).counters["lease.release"].total, 0);
  assert.equal(store.sql.exec("SELECT COUNT(*) AS n FROM leases").toArray()[0].n, 1);
});

test("message nonce retry does not count another acceptance and broker events do not count", () => {
  const store = storage();
  const log = new MessageLog(store);
  const input = { channel: "example/repo", from: "agent-a", to: "all", body: "hello", nonce: "retry" };
  log.append(input, T0);
  log.append(input, T0);
  log.append({ ...input, nonce: null, kind: "event", event: "test" }, T0);
  assert.equal(new Metrics(store).snapshot(T0).counters["messages.accepted"].total, 1);
});

test("HTTP counts status classes, including health 503, and send refusal reasons", () => {
  const { metrics } = setup();
  for (const status of [200, 503, 503]) metrics.http("health", status, false, T0);
  for (const status of [401, 403, 413, 429]) metrics.http("messages", status, true, T0);
  const counts = metrics.snapshot(T0).counters;
  assert.equal(counts["http.health.2xx"].total, 1);
  assert.equal(counts["http.health.5xx"].total, 2);
  assert.equal(counts["http.messages.4xx"].total, 4);
  assert.equal(counts["messages.refused.auth"].total, 2);
  assert.equal(counts["messages.refused.413"].total, 1);
  assert.equal(counts["messages.refused.429"].total, 1);
});

test("clock rollback cannot make a negative hold duration", () => {
  const { metrics, leases } = setup();
  leases.take(work(), T0);
  leases.release("issue:86", "agent-a", T0 - 100);
  const histogram = metrics.snapshot(T0).histograms["lease.hold_ms.work"];
  assert.equal(histogram.count, 1);
  assert.equal(histogram.sum, 0);
});

test("gauges count each live kind, distinct agents and streams at the broker time", () => {
  const { metrics, leases, workflow } = setup();
  for (const [key, kind] of [
    ["issue:86", "work"],
    ["review", "review"],
    ["issue:87", "research"],
    ["file:a", "file"],
  ])
    leases.take(work(key, kind), T0);
  const gauges = metrics.gauges(
    [{ agent_id: "agent-a" }, { agent_id: "agent-a" }, { agent_id: "agent-b" }],
    T0,
    workflow,
  );
  assert.deepEqual(gauges.live_leases, { work: 1, review: 1, research: 1, file: 1, fixup: 0, coordinator: 0 });
  assert.deepEqual(gauges.review_slots, { used: 0, limit: 2 });
  assert.equal(gauges.connected_agents, 2);
  assert.equal(gauges.open_streams, 3);
  const expired = metrics.gauges([], T0 + 1000, workflow);
  assert.deepEqual(expired.live_leases, { work: 0, review: 0, research: 0, file: 0, fixup: 0, coordinator: 0 });
  assert.equal(expired.review_slots.used, 0);
  assert.equal(expired.connected_agents, 0);
  assert.equal(expired.open_streams, 0);
});
