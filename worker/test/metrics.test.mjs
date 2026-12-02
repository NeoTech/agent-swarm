// Metrics endpoint tests from docs/protocol.md; all requests use local workerd and generated credentials.
import { test } from "node:test";
import assert from "node:assert/strict";
import { BASE, send, take, release, heartbeat, openStream } from "./support/broker.mjs";
import { startTokenBroker, issueToken, revoke } from "./support/tokens.mjs";

const headers = (token) => ({ Authorization: `Bearer ${token}` });
const metric = (mf, token, path = `${BASE}/metrics`) => mf.dispatchFetch(path, { headers: headers(token) });

test("metrics requires an admin role and validates the route", async () => {
  const { mf, secret } = await startTokenBroker();
  try {
    assert.equal((await mf.dispatchFetch(`${BASE}/metrics`)).status, 401);
    for (const role of ["reader", "sender", "worker", "coordinator", "channel-admin", "admin"]) {
      const { token } = await issueToken(mf, secret, `agent-${role}`, role);
      assert.equal((await metric(mf, token)).status, role === "admin" ? 200 : 403);
      if (role === "admin") {
        assert.equal((await metric(mf, token, `${BASE}/metrics?extra=1`)).status, 400);
        assert.equal(
          (await mf.dispatchFetch(`${BASE}/metrics`, { method: "POST", headers: headers(token) })).status,
          405,
        );
        assert.equal((await metric(mf, token, "http://localhost/metrics?channel=NeoTech/Camcraft")).status, 200);
        await revoke(mf, secret, { agent: "agent-admin" });
        assert.equal((await metric(mf, token)).status, 401);
      }
    }
    assert.equal((await metric(mf, secret)).status, 401);
  } finally {
    await mf.dispose();
  }
});

test("metrics counts leases, messages, edge refusals, presence and health", async () => {
  const { mf, secret } = await startTokenBroker();
  try {
    const admin = (await issueToken(mf, secret, "admin-agent", "admin")).token;
    const token = (
      await issueToken(mf, secret, "worker-agent", "worker", {
        limits: { messages_per_minute: 1, body_bytes: 16, leases: 8, streams: 4 },
      })
    ).token;
    const reader = (await issueToken(mf, secret, "reader-agent", "reader")).token;
    const stream = await openStream(mf, { token, subscribe: 0 });
    assert.equal((await take(mf, undefined, { key: "issue:86", kind: "work" }, { token })).status, 201);
    assert.equal((await take(mf, undefined, { key: "issue:86", kind: "work" }, { token: admin })).status, 409);
    await heartbeat(mf, undefined, { token });
    await release(mf, undefined, "issue:86", { token });
    await take(mf, undefined, { key: "review", kind: "review", pr: 86 }, { token });
    const input = { to: "all", body: "hello", nonce: "metrics-retry" };
    assert.equal((await send(mf, input, { token })).status, 201);
    assert.equal((await send(mf, { to: "all", body: "again" }, { token })).status, 429);
    assert.equal((await send(mf, { to: "all", body: "x".repeat(9000) }, { token })).status, 413);
    assert.equal((await send(mf, input, { token: reader })).status, 403);
    assert.equal((await mf.dispatchFetch(`${BASE}/messages`, { method: "POST" })).status, 401);
    await mf.dispatchFetch("http://localhost/health");
    const response = await metric(mf, admin);
    assert.equal(response.headers.get("Cache-Control"), "no-store");
    const data = await response.json();
    assert.deepEqual(data.gauges.live_leases, { work: 0, review: 1, research: 0, file: 0, fixup: 0, coordinator: 0 });
    assert.deepEqual(data.gauges.review_slots, { used: 0, limit: 2 });
    assert.equal(data.gauges.connected_agents, 1);
    assert.equal(data.gauges.open_streams, 1);
    assert.deepEqual(data.gauges.queues, {
      review: { depth: 0, oldest_age_ms: null },
      merge: { depth: 0, oldest_age_ms: null },
    });
    assert.deepEqual(data.gauges.hold, { hold: false, reason: null, source: null });
    for (const [name, count] of Object.entries({
      "lease.take": 2,
      "lease.renew": 1,
      "lease.release": 1,
      "lease.refused": 1,
      "lease.expired": 0,
      "messages.accepted": 1,
    })) {
      assert.equal(data.counters[name].total, count, name);
      assert.equal(data.counters[name].hour, count, name);
    }
    for (const reason of ["413", "429", "auth"]) assert.ok(data.counters[`messages.refused.${reason}`].total >= 1);
    assert.equal(data.http.counters["http.health.2xx"].total, 1);
    assert.equal(data.histograms["lease.hold_ms.work"].count, 1);
    stream.close();
  } finally {
    await mf.dispose();
  }
});

test("channel metrics do not include another channel's traffic", async () => {
  const { mf, secret } = await startTokenBroker();
  try {
    const token = (await issueToken(mf, secret, "admin-agent", "admin")).token;
    await mf.dispatchFetch("http://localhost/v1/channels/example/other/messages", { method: "POST" });
    const data = await (await metric(mf, token)).json();
    assert.equal(data.counters["messages.refused.auth"], undefined);
    assert.equal(data.http.counters["messages.refused.auth"].total, 1);
    assert.equal((await metric(mf, token, "http://localhost/v1/channels/example/other/metrics")).status, 401);
  } finally {
    await mf.dispose();
  }
});

test("metrics reads queue rules, slots, depth and hold through both routes", async () => {
  const { mf, secret } = await startTokenBroker();
  try {
    const token = (await issueToken(mf, secret, "admin-agent", "admin")).token;
    async function queue(input) {
      const response = await mf.dispatchFetch(`${BASE}/queue`, {
        method: "POST",
        headers: { ...headers(token), "Content-Type": "application/json" },
        body: JSON.stringify(input),
      });
      assert.ok(response.status < 300);
      return response.json();
    }
    await queue({ op: "rules", kind: "review", review_limit: 4, reason: "capacity" });
    await queue({ op: "enqueue", kind: "review", pr: 1, head: "a".repeat(40), base: "main", host: "host-a" });
    await queue({ op: "enqueue", kind: "merge", pr: 1, head: "a".repeat(40), base: "main" });
    await queue({ op: "hold", kind: "merge", hold: true, reason: "check main" });
    for (const path of [`${BASE}/metrics`, "http://localhost/metrics?channel=NeoTech/Camcraft"]) {
      const response = await metric(mf, token, path);
      assert.equal(response.status, 200);
      const { gauges } = await response.json();
      assert.deepEqual(gauges.review_slots, { used: 1, limit: 4 });
      for (const kind of ["review", "merge"]) {
        assert.equal(gauges.queues[kind].depth, 1);
        assert.ok(gauges.queues[kind].oldest_age_ms >= 0);
      }
      assert.deepEqual(gauges.hold, { hold: true, reason: "check main", source: "manual" });
    }
  } finally {
    await mf.dispose();
  }
});
