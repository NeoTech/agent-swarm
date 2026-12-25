// Unit tests of the open streams of a channel (worker/src/stream_desk.ts, NeoTech/agent-swarm#642) with test sockets and local SQLite; Cloudflare WebSocket Hibernation API docs.

import assert from "node:assert/strict";
import { test } from "node:test";
import { mintToken } from "../dist/auth.js";
import { StreamDesk } from "../dist/stream_desk.js";
import { defaultLimits } from "../dist/token_rules.js";
import { TokenTable } from "../dist/token_table.js";
import { storage } from "./support/sqlite.mjs";

/** A socket whose client does not answer a close: it stays in the list. */
function socket(attachment) {
  let kept = attachment;
  return {
    sent: [],
    closed: [],
    deserializeAttachment: () => kept,
    serializeAttachment(value) {
      kept = value;
    },
    send(frame) {
      this.sent.push(frame);
    },
    close(code, reason) {
      this.closed.push([code, reason]);
    },
  };
}

test("a stream whose token ended on an older broker ends at its next frame", async () => {
  const now = Date.now();
  const tokens = new TokenTable(storage());
  const reader = async (agent) => {
    const { id, hash } = await mintToken();
    const input = { agent, role: "worker", limits: defaultLimits("worker"), ttl_days: 1 };
    assert.ok(tokens.issue(id, hash, input, "test", now).ok);
    return socket({ agent, role: "worker", token: id, subscribed: true, expires: now + 60_000 });
  };
  const old = await reader("old");
  const live = await reader("live");
  const local = socket({ agent: "local", role: "worker", token: null, subscribed: true, expires: null });
  // The state of the socket has no mark: an older broker only closed it.
  tokens.revoke({ agent: "old" }, "test", now);
  const desk = new StreamDesk({ getWebSockets: () => [old, live, local] }, tokens);

  assert.equal(desk.reader(old, now), null);
  assert.deepEqual(old.closed, [[4401, "token revoked"]]);
  assert.equal(desk.reader(live, now).agent, "live");
  desk.broadcast("text", now);
  assert.deepEqual([old.sent, live.sent, local.sent], [[], ["text"], ["text"]]);

  // The end of each stream includes a stream with no token.
  desk.close(null, "token revoked");
  for (const ws of [live, local]) {
    assert.deepEqual(ws.closed, [[4401, "token revoked"]]);
    assert.equal(desk.reader(ws, now), null);
  }
  desk.broadcast("late", now);
  assert.deepEqual([live.sent, local.sent], [["text"], ["text"]]);
});
