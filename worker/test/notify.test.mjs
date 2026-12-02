// The notify flag of a text message (NeoTech/agent-swarm#228, docs/protocol.md sections 4 and 23): parser, role check, log, replay and backup; local Miniflare and SQLite only.
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { test } from "node:test";
import { ChannelBackup } from "../dist/backup.js";
import { LeaseTable } from "../dist/lease_table.js";
import { MessageLog } from "../dist/log.js";
import { parseSendBody } from "../dist/validate.js";
import { BASE } from "./support/broker.mjs";
import { issueToken, startTokenBroker } from "./support/tokens.mjs";
import { storage } from "./support/sqlite.mjs";

const CHANNEL = "example/test";
const T0 = Date.parse("2026-12-01T00:00:00.000Z");
const text = (extra = {}) =>
  JSON.stringify({ to: "all", body: "Release v0.1.3 is out", nonce: "notify-key-01", ...extra });

test("the parser accepts notify only as a boolean on a msg and keeps only true", () => {
  assert.deepEqual(parseSendBody(text({ notify: true })).value, {
    to: "all",
    body: "Release v0.1.3 is out",
    nonce: "notify-key-01",
    notify: true,
  });
  assert.equal(parseSendBody(text({ kind: "msg", notify: true })).value.notify, true);
  assert.equal(Object.hasOwn(parseSendBody(text({ notify: false })).value, "notify"), false);
  for (const notify of [null, "true", 1, 0, {}, []]) {
    const refusal = parseSendBody(text({ notify })).refusal;
    assert.equal(refusal?.status, 400, JSON.stringify(notify));
    assert.match(refusal.message, /notify must be a boolean on a msg/);
  }
  assert.equal(parseSendBody(text({ kind: "command", command: { cmd: "stop", args: [] }, notify: true })).ok, false);
  assert.equal(parseSendBody(text({ kind: "ack", reply_to: 1, body: "", notify: true })).ok, false);
});

async function broker(t) {
  const { mf, secret } = await startTokenBroker();
  t.after(() => mf.dispose());
  const tokens = {};
  for (const role of ["reader", "sender", "worker", "coordinator", "admin", "channel-admin", "bridge"])
    tokens[role] = await issueToken(mf, secret, `agent-${role}`, role);
  const send = (role, body) =>
    mf.dispatchFetch(`${BASE}/messages`, {
      method: "POST",
      headers: { Authorization: `Bearer ${tokens[role].token}`, "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
  const replay = async () =>
    (
      await (
        await mf.dispatchFetch(`${BASE}/messages?after=0`, {
          headers: { Authorization: `Bearer ${tokens.reader.token}` },
        })
      ).json()
    ).messages;
  return { send, replay };
}

test("worker and up can send notify; sender and reader get 403 and nothing is stored", async (t) => {
  const { send, replay } = await broker(t);
  for (const role of ["sender", "reader"]) {
    const refused = await send(role, { to: "all", body: "Check the build", notify: true, nonce: `notify-${role}-1` });
    assert.equal(refused.status, 403, role);
    assert.equal((await refused.json()).error.code, "forbidden");
  }
  assert.deepEqual(await replay(), []);
  const plain = await send("sender", { to: "all", body: "Check the build", nonce: "plain-sender-1" });
  assert.equal(plain.status, 201, "a sender still sends a plain message");
  for (const role of ["worker", "coordinator"]) {
    const sent = await send(role, {
      to: "all",
      body: "Release v0.1.3 is out",
      notify: true,
      nonce: `notify-${role}-1`,
    });
    assert.equal(sent.status, 201, role);
    const stored = await sent.json();
    assert.equal(stored.notify, true);
    assert.equal(stored.from, `agent-${role}`);
    // A retry with the same nonce gives the stored message, with its flag.
    const retry = await send(role, {
      to: "all",
      body: "Release v0.1.3 is out",
      notify: true,
      nonce: `notify-${role}-1`,
    });
    assert.equal(retry.status, 200);
    assert.equal((await retry.json()).notify, true);
  }
  const off = await send("worker", { to: "all", body: "Check the build", notify: false, nonce: "notify-off-01" });
  assert.equal(off.status, 201);
  assert.equal(Object.hasOwn(await off.json(), "notify"), false);
  const messages = await replay();
  assert.deepEqual(
    messages.map((message) => [message.from, message.notify ?? null]),
    [
      ["agent-sender", null],
      ["agent-worker", true],
      ["agent-coordinator", true],
      ["agent-worker", null],
    ],
  );
});

test("over HTTP: admin sends notify; channel-admin and bridge get 403; a sender retry with the same nonce stays 403", async (t) => {
  const { send, replay } = await broker(t);
  const body = { to: "all", body: "Release v0.1.3 is out", notify: true };
  for (const role of ["channel-admin", "bridge"]) {
    const refused = await send(role, { ...body, nonce: `notify-${role}-1` });
    assert.equal(refused.status, 403, role);
    assert.equal((await refused.json()).error.code, "forbidden", role);
  }
  // A refused request stores nothing, so the same request again is refused
  // again and stores nothing.
  for (let attempt = 0; attempt < 2; attempt++) {
    const refused = await send("sender", { ...body, nonce: "notify-retry-01" });
    assert.equal(refused.status, 403, `sender attempt ${attempt}`);
  }
  assert.deepEqual(await replay(), []);
  const sent = await send("admin", { ...body, nonce: "notify-admin-01" });
  assert.equal(sent.status, 201);
  assert.equal((await sent.json()).notify, true);
  // Nonces are kept for each sender. The sender stores a plain message, then
  // sends the same nonce with notify. The role check comes before the retry
  // lookup, so the answer is 403 and not the stored message.
  const plain = await send("sender", { to: "all", body: body.body, nonce: "notify-plain-01" });
  assert.equal(plain.status, 201);
  const again = await send("sender", { ...body, nonce: "notify-plain-01" });
  assert.equal(again.status, 403);
  assert.equal((await again.json()).error.code, "forbidden");
  assert.deepEqual(
    (await replay()).map((message) => [message.from, message.notify ?? null]),
    [
      ["agent-admin", true],
      ["agent-sender", null],
    ],
  );
});

test("notify on a command or an ack is refused at the edge", async (t) => {
  const { send } = await broker(t);
  const command = await send("coordinator", {
    to: "all",
    kind: "command",
    body: "stop",
    command: { cmd: "stop", args: [] },
    notify: true,
    nonce: "notify-command-1",
  });
  assert.equal(command.status, 400);
  const ack = await send("worker", {
    to: "all",
    kind: "ack",
    body: "",
    reply_to: 1,
    notify: true,
    nonce: "notify-ack-01",
  });
  assert.equal(ack.status, 400);
});

function local() {
  const db = storage();
  const log = new MessageLog(db);
  // The lease table makes the tables that a backup export reads.
  new LeaseTable(db, { ttlMs: 900_000, reviewLimitMs: 5_400_000 }, randomUUID);
  return { log, backup: new ChannelBackup(db, log) };
}

test("notify survives backup restore; an old stored message has no flag; a bad flag in a snapshot is refused", () => {
  const source = local();
  const old = source.log.append(
    { channel: CHANNEL, from: "agent", to: "all", body: "old", nonce: "old-message-1" },
    T0,
  );
  const flagged = source.log.append(
    { channel: CHANNEL, from: "agent", to: "all", body: "Release", nonce: "notify-backup", notify: true },
    T0 + 1,
  ).message;
  assert.equal(Object.hasOwn(old.message, "notify"), false);
  assert.equal(flagged.notify, true);
  const snapshot = source.backup.export(CHANNEL, T0 + 2);
  const target = local();
  target.backup.restore(snapshot, CHANNEL, T0 + 3);
  assert.deepEqual(target.log.replay(0, 100, T0 + 3).messages, [old.message, flagged]);
  for (const notify of [false, "true", 1]) {
    const copy = structuredClone(snapshot);
    copy.messages[1].extra = JSON.stringify({ notify });
    assert.throws(() => local().backup.restore(copy, CHANNEL, T0 + 3), JSON.stringify(notify));
  }
});
