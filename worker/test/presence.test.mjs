// Presence route and stream lifecycle tests in Miniflare plus snapshot unit tests, from NeoTech/agent-swarm#63.

import assert from "node:assert/strict";
import { test } from "node:test";

import { presence as snapshot } from "../dist/presence.js";
import { BASE, heartbeat, openStream } from "./support/broker.mjs";
import { issueToken, revoke, startTokenBroker } from "./support/tokens.mjs";
import { waitFor } from "./support/wait.mjs";

const OTHER = "http://localhost/v1/channels/example/other";

function presence(mf, token, base = BASE, options = {}) {
  return mf.dispatchFetch(`${base}/presence${options.query ?? ""}`, {
    method: options.method,
    headers: token === undefined ? {} : { Authorization: `Bearer ${token}` },
  });
}

async function streams(mf, token) {
  const response = await presence(mf, token);
  assert.equal(response.status, 200);
  return (await response.json()).streams;
}

test("each channel role can read presence only in the channel that issued the token", async (t) => {
  const { mf, secret } = await startTokenBroker();
  t.after(() => mf.dispose());
  for (const role of ["reader", "sender", "worker", "coordinator", "admin", "channel-admin"]) {
    const { token } = await issueToken(mf, secret, `test-${role}`, role);
    const response = await presence(mf, token);
    assert.equal(response.status, 200, role);
    assert.match(response.headers.get("Cache-Control") ?? "", /\bno-store\b/);
    assert.deepEqual(await response.json(), { streams: [], jobs: [] });
    assert.equal((await presence(mf, token, OTHER)).status, 401, role);
    assert.equal((await presence(mf, token, BASE, { method: "POST" })).status, 405);
    assert.equal((await presence(mf, token, BASE, { query: "?extra=1" })).status, 400);
  }
  assert.equal((await presence(mf)).status, 401);
  assert.equal((await presence(mf, secret)).status, 401);
});

test("presence counts open streams by agent and follows heartbeats, closes and revocation", async (t) => {
  const { mf, secret } = await startTokenBroker();
  t.after(() => mf.dispose());
  const reader = await issueToken(mf, secret, "agent-one", "reader");
  const worker = await issueToken(mf, secret, "agent-one", "worker");
  const sender = await issueToken(mf, secret, "agent-two", "sender");
  const outside = await issueToken(mf, secret, "outside", "reader", {}, { base: OTHER });
  const first = await openStream(mf, { token: reader.token, subscribe: 0 });
  const second = await openStream(mf, { token: worker.token });
  const third = await openStream(mf, { token: sender.token, subscribe: 0 });
  await openStream(mf, { token: outside.token, base: OTHER });

  const response = await presence(mf, reader.token);
  assert.equal(response.status, 200);
  const text = await response.text();
  for (const credential of [secret, reader.token, worker.token, sender.token, outside.token]) {
    assert.ok(!text.includes(credential), "presence must omit credentials");
  }
  for (const { token_id } of [reader, worker, sender, outside]) {
    assert.ok(!text.includes(token_id), "presence must omit token ids");
  }
  const before = JSON.parse(text).streams;
  assert.equal(before.length, 3);
  assert.deepEqual(before.map((row) => [row.agent_id, row.role, row.streams]).sort(), [
    ["agent-one", "reader", 2],
    ["agent-one", "worker", 2],
    ["agent-two", "sender", 1],
  ]);
  for (const row of before) {
    assert.deepEqual(Object.keys(row).sort(), [
      "agent_id",
      "client_kind",
      "client_version",
      "connected_at",
      "deny_policy",
      "host",
      "last_seen",
      "pinned_version",
      "process_behind",
      "process_read",
      "process_version",
      "role",
      "stale",
      "stalled",
      "state",
      "streams",
      "wrap",
    ]);
    assert.equal(row.connected_at, new Date(row.connected_at).toISOString());
    assert.equal(row.stale, false);
  }
  const readerBefore = before.find((row) => row.role === "reader");
  // Issue #219: wait until the broker clock is past the connection (the HTTP heartbeat of a different
  // agent with no stream moves no presence row), so the stream heartbeat must give a later Last seen.
  const clock = await issueToken(mf, secret, "clock-probe", "worker");
  await waitFor(async () => {
    const beat = await heartbeat(mf, undefined, { token: clock.token });
    assert.equal(beat.status, 200, JSON.stringify(beat.body));
    return Date.parse(beat.body.now) > Date.parse(readerBefore.connected_at);
  }, "the broker clock moves past the connection");
  first.ws.send(JSON.stringify({ op: "heartbeat" }));
  await first.until((frames) => frames.some((frame) => frame.op === "heartbeat"), "the heartbeat answer");
  const reply = first.frames.find((frame) => frame.op === "heartbeat");
  const readerAfter = (await streams(mf, reader.token)).find((row) => row.role === "reader");
  assert.equal(readerAfter.connected_at, readerBefore.connected_at);
  assert.equal(readerAfter.last_seen, reply.now);
  assert.ok(Date.parse(readerAfter.last_seen) > Date.parse(readerBefore.connected_at));

  second.close();
  await second.until(() => second.closeCode() !== null, "the closed stream");
  const afterClose = await streams(mf, reader.token);
  assert.deepEqual(afterClose.map((row) => [row.agent_id, row.role, row.streams]).sort(), [
    ["agent-one", "reader", 1],
    ["agent-two", "sender", 1],
  ]);

  assert.equal((await revoke(mf, secret, { token_id: sender.token_id })).status, 200);
  await third.until(() => third.closeCode() !== null, "the revoked stream");
  assert.equal(third.closeCode(), 4401);
  assert.deepEqual(await streams(mf, reader.token), [{ ...readerAfter, streams: 1 }]);
  assert.equal((await presence(mf, sender.token)).status, 401);
});

test("presence marks a stream stale after two heartbeat intervals and keeps legacy streams", async () => {
  const now = Date.parse("2026-11-29T00:15:00.000Z");
  const twoIntervals = 10 * 60 * 1000;
  const base = { role: "reader", subscribed: true, token: null, expires: null };
  const socket = (agent, fields = {}, readyState = WebSocket.OPEN) => ({
    readyState,
    deserializeAttachment: () => ({ ...base, agent, ...fields }),
  });
  const response = snapshot(
    [
      socket("legacy"),
      socket("fresh", { connectedAt: now - twoIntervals, lastSeen: now - twoIntervals + 1 }),
      socket("stale", { connectedAt: now - twoIntervals, lastSeen: now - twoIntervals }),
      socket("closed", {}, WebSocket.CLOSING),
      socket("expired", { expires: now }),
    ],
    now,
  );
  const rows = (await response.json()).streams;
  assert.deepEqual(rows.map((row) => [row.agent_id, row.stale]).sort(), [
    ["fresh", false],
    ["legacy", null],
    ["stale", true],
  ]);
  const legacy = rows.find((row) => row.agent_id === "legacy");
  assert.equal(legacy.connected_at, null);
  assert.equal(legacy.last_seen, null);
});
