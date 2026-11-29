// Local tests of message delivery in workerd through Miniflare: no lost message, no duplicate, order, replay from a sequence after a reconnect. No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { BUILD_VERSION } from "../dist/version.js";
import { openStream, replay, send, startBroker } from "./support/broker.mjs";

let mf;
before(async () => {
  mf = await startBroker();
});
after(async () => {
  await mf?.dispose();
});

const channel = (name) => `http://localhost/v1/channels/NeoTech/${name}`;
const range = (from, to) => Array.from({ length: to - from + 1 }, (_, i) => from + i);

test("no lost message: each accepted send is in the log and on the stream, in order", async () => {
  const base = channel("no-loss");
  const reader = await openStream(mf, { base, subscribe: 0 });
  const total = 60;
  const answers = await Promise.all(
    range(1, total).map(async (i) => {
      const res = await send(mf, { body: `message ${i}` }, { base, agent: `agent-${i % 4}` });
      assert.equal(res.status, 201);
      return res.json();
    }),
  );
  // Each answer has a seq, and the seqs are 1..total with no gap and no repeat.
  assert.deepEqual(
    answers.map((m) => m.seq).sort((a, b) => a - b),
    range(1, total),
  );
  // The log has exactly what the senders were told.
  const log = await replay(mf, "?limit=500", { base });
  assert.equal(log.body.last_seq, total);
  assert.deepEqual(
    log.body.messages.map((m) => m.seq),
    range(1, total),
  );
  const bySeq = new Map(answers.map((m) => [m.seq, m]));
  for (const stored of log.body.messages) assert.deepEqual(stored, bySeq.get(stored.seq));
  // The stream reader got each message one time, in seq order.
  await reader.until(() => reader.messages().length >= total, "all messages on the stream");
  assert.deepEqual(reader.messages(), log.body.messages);
  // The times never go down.
  const times = log.body.messages.map((m) => Date.parse(m.ts));
  assert.ok(times.every((t, i) => i === 0 || t >= times[i - 1]));
  reader.close();
});

test("the seq in the answer is already in the log when the sender gets the answer", async () => {
  const base = channel("stored-first");
  for (const i of range(1, 10)) {
    const stored = await (await send(mf, { body: `m${i}` }, { base })).json();
    const log = await replay(mf, `?after=${stored.seq - 1}&limit=1`, { base });
    assert.deepEqual(log.body.messages, [stored]);
  }
});

test("replay from a sequence after a reconnect gives exactly the missed messages", async () => {
  const base = channel("reconnect");
  const first = await openStream(mf, { base, subscribe: 0 });
  for (const i of range(1, 5)) await send(mf, { body: `before ${i}` }, { base });
  await first.until(() => first.messages().length === 5, "5 messages");
  const cursor = first.messages().at(-1).seq;
  assert.equal(cursor, 5);
  first.close();

  // The reader is away. These messages must not be lost.
  for (const i of range(6, 12)) await send(mf, { body: `away ${i}` }, { base });

  // HTTPS replay from the cursor, in pages.
  const page1 = await replay(mf, `?after=${cursor}&limit=3`, { base });
  assert.deepEqual(
    page1.body.messages.map((m) => m.seq),
    [6, 7, 8],
  );
  assert.equal(page1.body.last_seq, 12);
  assert.equal(page1.body.gap, undefined);
  const page2 = await replay(mf, "?after=8&limit=500", { base });
  assert.deepEqual(
    page2.body.messages.map((m) => m.seq),
    [9, 10, 11, 12],
  );
  assert.deepEqual((await replay(mf, "?after=12", { base })).body.messages, []);

  // WebSocket subscribe from the cursor: the backlog first, then the live messages.
  const second = await openStream(mf, { base, subscribe: cursor });
  assert.deepEqual(second.frames[0], {
    op: "subscribed",
    protocol: 1,
    version: BUILD_VERSION,
    after: 5,
    first_seq: 1,
    last_seq: 12,
  });
  await send(mf, { body: "live 13" }, { base });
  await second.until(() => second.messages().length === 8, "backlog and live");
  assert.deepEqual(
    second.messages().map((m) => m.seq),
    range(6, 13),
  );
  assert.deepEqual(
    second
      .messages()
      .map((m) => m.body)
      .slice(0, 2),
    ["away 6", "away 7"],
  );
  second.close();
});

test("two readers get the same messages, and a closed reader does not stop a send", async () => {
  const base = channel("two-readers");
  const a = await openStream(mf, { base, subscribe: 0, agent: "reader-a" });
  const b = await openStream(mf, { base, subscribe: 0, agent: "reader-b" });
  await send(mf, { body: "one" }, { base });
  await Promise.all([a.until(() => a.messages().length === 1), b.until(() => b.messages().length === 1)]);
  a.close();
  assert.equal((await send(mf, { body: "two" }, { base })).status, 201);
  assert.equal((await send(mf, { body: "three" }, { base })).status, 201);
  await b.until(() => b.messages().length === 3, "reader b gets all");
  assert.deepEqual(
    b.messages().map((m) => m.body),
    ["one", "two", "three"],
  );
  b.close();
});

test("a retry with the same nonce stores nothing and gives the first seq", async () => {
  const base = channel("retry");
  const reader = await openStream(mf, { base, subscribe: 0 });
  const first = await send(mf, { body: "once", nonce: "retry-key-1" }, { base });
  assert.equal(first.status, 201);
  const stored = await first.json();
  const retries = await Promise.all(range(1, 5).map(() => send(mf, { body: "once", nonce: "retry-key-1" }, { base })));
  for (const retry of retries) {
    assert.equal(retry.status, 200);
    assert.deepEqual(await retry.json(), stored);
  }
  // The same nonce from a different agent is a different message.
  const other = await send(mf, { body: "once", nonce: "retry-key-1" }, { base, agent: "agent-other" });
  assert.equal(other.status, 201);
  assert.equal((await other.json()).seq, 2);
  // Concurrent first sends with one nonce give one message.
  const racing = await Promise.all(range(1, 8).map(() => send(mf, { body: "race", nonce: "retry-key-2" }, { base })));
  assert.deepEqual(racing.map((r) => r.status).sort(), [200, 200, 200, 200, 200, 200, 200, 201]);
  const log = await replay(mf, "", { base });
  assert.deepEqual(
    log.body.messages.map((m) => m.seq),
    [1, 2, 3],
  );
  await reader.until(() => reader.messages().length >= 3);
  assert.deepEqual(
    reader.messages().map((m) => m.seq),
    [1, 2, 3],
  );
  reader.close();
});

test("the channel key ignores case and channels do not mix", async () => {
  const lower = "http://localhost/v1/channels/neotech/CASE-test";
  const upper = "http://localhost/v1/channels/NeoTech/case-test";
  const one = await (await send(mf, { body: "a" }, { base: upper })).json();
  const two = await (await send(mf, { body: "b" }, { base: lower })).json();
  assert.deepEqual([one.seq, two.seq], [1, 2]);
  assert.equal(two.channel, "NeoTech/case-test", "the name of the first sender");
  const elsewhere = await replay(mf, "", { base: channel("case-test-2") });
  assert.equal(elsewhere.body.last_seq, 0);
});

test("the log and the sequence survive a broker restart", async () => {
  const dir = await mkdtemp(join(tmpdir(), "coor-test-"));
  const base = channel("restart");
  try {
    let broker = await startBroker({ persist: dir });
    const sent = [];
    for (const i of range(1, 3))
      sent.push(await (await send(broker, { body: `m${i}`, nonce: `nonce-000${i}` }, { base })).json());
    await broker.dispose();
    broker = await startBroker({ persist: dir });
    try {
      assert.deepEqual((await replay(broker, "", { base })).body.messages, sent);
      const retry = await send(broker, { body: "m3", nonce: "nonce-0003" }, { base });
      assert.equal(retry.status, 200, "the retry key survives the restart");
      assert.equal((await (await send(broker, { body: "m4" }, { base })).json()).seq, 4);
      const reader = await openStream(broker, { base, subscribe: 2 });
      await reader.until(() => reader.messages().length === 2);
      assert.deepEqual(
        reader.messages().map((m) => m.seq),
        [3, 4],
      );
      reader.close();
    } finally {
      await broker.dispose();
    }
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test("a subscribe with a backlog over the limit is refused, and replay then subscribe loses nothing", async () => {
  const base = channel("backlog");
  const total = 1003;
  for (let i = 1; i <= total; i += 50) {
    await Promise.all(range(i, Math.min(i + 49, total)).map((n) => send(mf, { body: `b${n}` }, { base })));
  }
  const reader = await openStream(mf, { base, subscribe: 0 });
  assert.equal(reader.frames[0].op, "error");
  assert.equal(reader.frames[0].error.code, "too_large");
  // The reader does what the error says: replay, then subscribe from its cursor.
  let cursor = 0;
  const seen = [];
  while (cursor < 500) {
    const page = await replay(mf, `?after=${cursor}&limit=250`, { base });
    seen.push(...page.body.messages.map((m) => m.seq));
    cursor = seen.at(-1);
  }
  reader.ws.send(JSON.stringify({ op: "subscribe", after: cursor }));
  await reader.until(() => reader.messages().length === total - cursor, "the rest of the backlog");
  seen.push(...reader.messages().map((m) => m.seq));
  assert.deepEqual(seen, range(1, total));
  reader.close();
});

test("a request with an incompatible protocol stores no message", async () => {
  const base = channel("protocol-conflict");
  const res = await send(mf, { body: "do not store" }, { base, headers: { "Coor-Protocol": "2" } });
  assert.equal(res.status, 400);
  assert.equal((await res.json()).error.code, "unsupported_protocol");
  assert.equal((await replay(mf, "", { base })).body.last_seq, 0);

  const accepted = await send(mf, { body: "store this" }, { base, headers: { "Coor-Protocol": "1" } });
  assert.equal(accepted.status, 201);
});
