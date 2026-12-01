// Unit tests of the message log (worker/src/log.ts) on node:sqlite with a test clock: retention, the gap report, the sequence and the retry key.

import { test } from "node:test";
import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { MessageLog } from "../dist/log.js";
import { RETENTION_MS } from "../dist/protocol.js";
import { fakeToken } from "./support/tokens.mjs";

/** A LogStorage on an in-memory SQLite. `failOn` makes one statement fail, to test the rollback. */
function storage() {
  const db = new DatabaseSync(":memory:");
  const self = {
    failOn: null,
    sql: {
      exec(query, ...bindings) {
        if (self.failOn !== null && query.startsWith(self.failOn)) {
          self.failOn = null;
          throw new Error("test: storage write failed");
        }
        const rows = db.prepare(query).all(...bindings);
        return { toArray: () => rows };
      },
    },
    transactionSync(closure) {
      db.exec("SAVEPOINT t");
      try {
        const result = closure();
        db.exec("RELEASE t");
        return result;
      } catch (error) {
        db.exec("ROLLBACK TO t");
        db.exec("RELEASE t");
        throw error;
      }
    },
  };
  return self;
}

const input = (body, nonce = null, from = "agent-a") => ({ channel: "NeoTech/Camcraft", from, to: "all", body, nonce });
const DAY = 24 * 60 * 60 * 1000;
const T0 = Date.UTC(2026, 10, 1);

test("the sequence starts at 1 and has no gap", () => {
  const log = new MessageLog(storage());
  assert.deepEqual(log.replay(0, 100, T0), { messages: [], first_seq: 1, last_seq: 0 });
  for (let i = 1; i <= 5; i++) assert.equal(log.append(input(`m${i}`), T0 + i).message.seq, i);
  const all = log.replay(0, 100, T0 + 10);
  assert.deepEqual(
    all.messages.map((m) => m.seq),
    [1, 2, 3, 4, 5],
  );
  assert.equal(all.messages[0].ts, "2026-11-01T00:00:00.001Z");
  assert.deepEqual(
    log.replay(3, 1, T0 + 10).messages.map((m) => m.seq),
    [4],
  );
  assert.equal(log.countAfter(2), 3);
});

test("a failed write gives no seq, and the next message gets the next seq with no gap", () => {
  const store = storage();
  const log = new MessageLog(store);
  log.append(input("one"), T0);
  store.failOn = "INSERT INTO messages";
  assert.throws(() => log.append(input("lost", "nonce-aaaa"), T0 + 1), /storage write failed/);
  // The counter write comes after the insert. A failure there must also roll back the insert.
  store.failOn = "INSERT INTO meta (key, num)";
  assert.throws(() => log.append(input("lost 2", "nonce-bbbb"), T0 + 2), /storage write failed/);
  assert.equal(log.replay(0, 100, T0 + 3).last_seq, 1);
  const retry = log.append(input("lost 2", "nonce-bbbb"), T0 + 4);
  assert.equal(retry.created, true);
  assert.equal(retry.message.seq, 2);
  assert.deepEqual(
    log.replay(0, 100, T0 + 5).messages.map((m) => m.body),
    ["one", "lost 2"],
  );
});

test("the retry key is the pair of sender and nonce", (t) => {
  const warn = t.mock.method(console, "warn", () => {});
  const log = new MessageLog(storage());
  const first = log.append(input("a", "nonce-0001"), T0);
  const again = log.append(input("a", "nonce-0001"), T0 + 5);
  assert.equal(again.created, false);
  assert.deepEqual(again.message, first.message);
  assert.equal(warn.mock.callCount(), 0, "an equal retry gives no diagnostic");
  // A known nonce with a different body: the stored message is the answer, with one diagnostic that has no message text.
  const changed = log.append(input("secret other text", "nonce-0001"), T0 + 5);
  assert.equal(changed.created, false);
  assert.deepEqual(changed.message, first.message);
  assert.equal(warn.mock.callCount(), 1);
  const line = warn.mock.calls[0].arguments.join(" ");
  assert.match(line, /known nonce with a different message/);
  assert.ok(!line.includes("secret other text") && !line.includes("nonce-0001"), line);
  assert.equal(log.append(input("a", "nonce-0001", "agent-b"), T0 + 6).message.seq, 2);
  assert.equal(log.append(input("a"), T0 + 7).message.seq, 3);
  assert.equal(log.append(input("a"), T0 + 8).message.seq, 4, "no nonce: each send is a new message");
});

test("a broker clock that goes back does not put a message before an older one", () => {
  const log = new MessageLog(storage());
  log.append(input("a"), T0 + 1000);
  const late = log.append(input("b"), T0);
  assert.equal(late.message.ts, new Date(T0 + 1000).toISOString());
});

test("retention deletes a message after 14 days and the replay reports the gap", () => {
  const log = new MessageLog(storage());
  log.append(input("old 1", "nonce-old1"), T0);
  log.append(input("old 2"), T0 + DAY);
  log.append(input("new 3"), T0 + 10 * DAY);
  assert.equal(log.purge(T0 + RETENTION_MS), 0, "exactly 14 days old is kept");
  assert.equal(log.oldestTs(), T0);
  const later = T0 + RETENTION_MS + DAY + 1;
  const page = log.replay(0, 100, later);
  assert.deepEqual(
    page.messages.map((m) => m.seq),
    [3],
  );
  assert.deepEqual(page.gap, { from: 1, to: 2 });
  assert.equal(page.first_seq, 3);
  assert.equal(page.last_seq, 3);
  assert.equal(log.replay(2, 100, later).gap, undefined, "a cursor at the deleted end has no gap");
  assert.deepEqual(log.replay(1, 100, later).gap, { from: 2, to: 2 });
  // The nonce of a deleted message is free again, and the seq does not go back.
  const reuse = log.append(input("old 1", "nonce-old1"), later);
  assert.equal(reuse.created, true);
  assert.equal(reuse.message.seq, 4);
});

test("the sequence continues after retention deleted the whole log", () => {
  const log = new MessageLog(storage());
  for (let i = 1; i <= 3; i++) log.append(input(`m${i}`), T0 + i);
  const later = T0 + 20 * DAY;
  assert.equal(log.purge(later), 3);
  assert.equal(log.oldestTs(), null);
  assert.deepEqual(log.replay(0, 100, later), { messages: [], first_seq: 4, last_seq: 3, gap: { from: 1, to: 3 } });
  assert.equal(log.append(input("m4"), later).message.seq, 4);
  assert.equal(log.channelName(), "NeoTech/Camcraft");
});

test("the log stores no text of the token form, in each field of a message, and a refused write gives no seq", () => {
  const log = new MessageLog(storage());
  const token = fakeToken();
  const lease = {
    op: "take",
    key: "issue:7",
    kind: "work",
    holder: "agent-a",
    lease_id: "q3V9x0aT2bK7mN4p",
    modules: [],
    expires_at: "2026-11-01T00:15:00.000Z",
    overlap: [],
  };
  const bad = [
    input(`my token is ${token}`),
    { ...input("x"), channel: `NeoTech/${token}` },
    { ...input("x", `n-${token}`) },
    { ...input("took a file"), kind: "lease", lease: { ...lease, key: `file:${token}` } },
    { ...input("took an issue"), kind: "lease", lease: { ...lease, modules: ["docs", `crates/${token}`] } },
    { ...input("x"), kind: "event", event: token },
  ];
  for (const message of bad) assert.throws(() => log.append(message, T0), /a message holds a text of the token form/);
  assert.deepEqual(log.replay(0, 100, T0), { messages: [], first_seq: 1, last_seq: 0 });
  assert.equal(log.channelName(), null, "the refused first message did not set the channel name");
  assert.equal(log.append({ ...input("took an issue"), kind: "lease", lease }, T0).message.seq, 1);
});

test("every new server message has a CLI-compatible sender", () => {
  const log = new MessageLog(storage());
  for (const kind of ["msg", "lease", "event"]) {
    for (const from of ["all", "web-console:operator", "bad/id", "x".repeat(65), ""]) {
      assert.throws(() => log.append({ ...input("refused", null, from), kind }, T0), /sender/);
      assert.equal(log.lastSeq(), 0);
    }
  }
  for (const from of ["broker", "worker-one", "web-console-operator", `web-console-${"x".repeat(32)}`]) {
    const saved = log.append(input("accepted", null, from), T0).message;
    assert.match(saved.from, /^[a-z0-9][a-z0-9._-]{0,63}$/);
    assert.notEqual(saved.from, "all");
  }
});
