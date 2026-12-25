// The end of a stream (NeoTech/agent-swarm#642) in workerd through Miniflare: a revoke ends an open stream for good. The units of worker/src/stream_desk.ts are in stream_desk.test.mjs. Each secret and each token is made in the test run.

import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { heartbeat, listLeases, send, take } from "./support/broker.mjs";
import { openRawStream } from "./support/raw_stream.mjs";
import { issueToken, revoke, startTokenBroker } from "./support/tokens.mjs";

let mf;
let secret;
let origin;
before(async () => {
  ({ mf, secret } = await startTokenBroker({ listen: true }));
  origin = (await mf.ready).origin;
});
after(async () => {
  await mf?.dispose();
});

const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

for (const [name, target] of [
  ["one token", (token) => ({ token_id: token.token_id })],
  ["an agent", () => ({ agent: "holder" })],
  ["each token of the channel", () => ({ all: true })],
]) {
  test(`after a revoke of ${name}, an open stream renews no lease and gets no frame`, async () => {
    const path = `/v1/channels/NeoTech/stream-${name.replaceAll(" ", "-")}`;
    const base = `http://localhost${path}`;
    const holder = await issueToken(mf, secret, "holder", "worker", {}, { base });
    const taken = await take(mf, undefined, { key: "issue:1", kind: "work" }, { token: holder.token, base });
    assert.equal(taken.status, 201);
    const stream = await openRawStream(`${origin}${path}`, holder.token);
    try {
      stream.send({ op: "subscribe", after: 0 });
      stream.send({ op: "heartbeat" });
      await stream.until(() => stream.frames.some((f) => f.op === "heartbeat"), "a heartbeat before the revoke");
      const [renewed] = stream.frames.find((f) => f.op === "heartbeat").leases;
      assert.equal(renewed.key, "issue:1");

      assert.equal((await revoke(mf, secret, target(holder), { base })).status, 200);
      await stream.until(() => stream.closeCode() !== null, "the close frame");
      assert.equal(stream.closeCode(), 4401);
      const seen = stream.frames.length;

      const other = await issueToken(mf, secret, "other", "sender", {}, { base });
      for (let n = 0; n < 3; n++) {
        await pause(20);
        stream.send({ op: "heartbeat" });
      }
      assert.equal((await send(mf, { body: "after" }, { token: other.token, base })).status, 201);
      await pause(100);
      const { leases } = (await listLeases(mf, undefined, { token: other.token, base })).body;
      assert.deepEqual(
        leases.map((l) => [l.key, l.expires_at]),
        [["issue:1", renewed.expires_at]],
        "the lease keeps its end time",
      );
      assert.equal(stream.frames.length, seen, "no frame after the close");
      assert.equal((await heartbeat(mf, undefined, { token: holder.token, base })).status, 401);
    } finally {
      stream.end();
    }
  });
}
