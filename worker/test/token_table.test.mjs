// Unit tests of the token table (worker/src/token_table.ts) on node:sqlite with a test clock: the hash at rest, revocation, expiry, the limits and a random sequence against a model. Each test token is random.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { KEEP_ENDED_MS, RATE_WINDOW_MS, TokenTable, sameHash } from "../dist/token_table.js";
import { DAY_MS, MAX_TOKENS_PER_AGENT, MAX_TOKENS_PER_CHANNEL, defaultLimits } from "../dist/token_rules.js";
import { hashToken, mintToken } from "../dist/auth.js";
import { prng, storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 10, 1);
const input = (agent = "agent-a", role = "worker", extra = {}) => ({
  agent,
  role,
  ttl_days: 90,
  limits: defaultLimits(role),
  ...extra,
});

async function issue(table, now, agent, role, extra) {
  const minted = await mintToken();
  const result = table.issue(minted.id, minted.hash, input(agent, role, extra), "admin secret", now);
  return { ...minted, result };
}

test("the table keeps the hash and never the token", async () => {
  const store = storage();
  const table = new TokenTable(store);
  const t = await issue(table, T0, "agent-a", "worker");
  assert.equal(t.result.ok, true);
  const rows = store.sql.exec("SELECT * FROM tokens").toArray();
  assert.equal(rows.length, 1);
  const text = JSON.stringify(rows);
  assert.ok(text.includes(t.hash));
  const secret = t.token.split(".")[2];
  assert.ok(!text.includes(secret) && !text.includes(t.token), "no token text in a row");
  assert.ok(!JSON.stringify(table.list(T0)).includes(t.hash), "the list has no hash");
  assert.ok(!JSON.stringify(t.result.value).includes(t.hash), "the issue answer has no hash");
});

test("a good token passes; a wrong hash and an unknown id get the same answer", async () => {
  const table = new TokenTable(storage());
  const t = await issue(table, T0, "agent-a", "sender");
  const good = table.check(t.id, t.hash, T0 + 1);
  assert.deepEqual(good.value, {
    id: t.id,
    agent: "agent-a",
    role: "sender",
    expires: T0 + 90 * DAY_MS,
    limits: defaultLimits("sender"),
  });
  const other = await hashToken(`coor1.${t.id}.${randomBytes(32).toString("base64url")}`);
  const wrong = table.check(t.id, other, T0 + 1);
  const unknown = table.check("0000000000000000", t.hash, T0 + 1);
  assert.deepEqual(wrong.refusal, { status: 401, code: "unauthorized", message: "bad token" });
  assert.deepEqual(unknown.refusal, wrong.refusal);
  assert.ok(sameHash("abc", "abc") && !sameHash("abc", "abd") && !sameHash("abc", "abcd"));
});

test("a token expires by the broker time and stays expired", async () => {
  const table = new TokenTable(storage());
  const t = await issue(table, T0, "agent-a", "worker", { ttl_days: 1 });
  assert.equal(table.check(t.id, t.hash, T0 + DAY_MS - 1).ok, true);
  const late = table.check(t.id, t.hash, T0 + DAY_MS);
  assert.equal(late.refusal.message, "the token is expired");
  assert.equal(table.list(T0 + DAY_MS)[0].state, "expired");
});

test("revocation: one token, each token of an agent, each token of the channel", async () => {
  const table = new TokenTable(storage());
  const a1 = await issue(table, T0, "agent-a", "worker");
  const a2 = await issue(table, T0, "agent-a", "reader");
  const b1 = await issue(table, T0, "agent-b", "worker");
  const c1 = await issue(table, T0, "agent-c", "admin");
  const live = (t, now = T0 + 5) => table.check(t.id, t.hash, now).ok;
  assert.equal(table.revoke({ token_id: "ffffffffffffffff" }, "x", T0 + 1), null, "unknown id");
  assert.deepEqual(table.revoke({ token_id: a1.id }, "admin secret", T0 + 1), [a1.id]);
  assert.deepEqual([live(a1), live(a2), live(b1)], [false, true, true]);
  assert.equal(table.check(a1.id, a1.hash, T0 + 5).refusal.message, "the token is revoked");
  assert.deepEqual(table.revoke({ token_id: a1.id }, "admin secret", T0 + 2), [], "a second revoke changes nothing");
  assert.deepEqual(table.revoke({ agent: "agent-a" }, "agent-c (token x)", T0 + 3), [a2.id]);
  assert.deepEqual(table.revoke({ agent: "no-such-agent" }, "x", T0 + 3), []);
  assert.deepEqual([live(a2), live(b1), live(c1)], [false, true, true]);
  assert.deepEqual(table.revoke({ all: true }, "admin secret", T0 + 4).sort(), [b1.id, c1.id].sort());
  assert.deepEqual(
    [a1, a2, b1, c1].map((t) => live(t)),
    [false, false, false, false],
  );
  const listed = table.list(T0 + 5);
  assert.deepEqual(
    listed.map((t) => t.state),
    ["revoked", "revoked", "revoked", "revoked"],
  );
  assert.equal(listed.find((t) => t.token_id === a2.id).revoked_by, "agent-c (token x)");
  assert.equal(
    listed.find((t) => t.token_id === a1.id).revoked_at,
    new Date(T0 + 1).toISOString(),
    "the first revoke time stays",
  );
  // A new token of a revoked agent works: this is the rotation.
  const next = await issue(table, T0 + 6, "agent-a", "worker");
  assert.equal(live(next, T0 + 7), true);
  assert.equal(live(a1, T0 + 7), false);
});

test("the count of live tokens has a limit for an agent and for a channel", async () => {
  const table = new TokenTable(storage());
  const first = [];
  for (let i = 0; i < MAX_TOKENS_PER_AGENT; i++) first.push(await issue(table, T0, "agent-a", "worker"));
  assert.ok(first.every((t) => t.result.ok));
  const over = await issue(table, T0, "agent-a", "worker");
  assert.equal(over.result.refusal.code, "token_limit");
  assert.equal(over.result.refusal.status, 409);
  assert.equal(table.check(over.id, over.hash, T0).ok, false, "a refused token is not stored");
  table.revoke({ token_id: first[0].id }, "x", T0);
  assert.equal((await issue(table, T0, "agent-a", "worker")).result.ok, true, "a revoked token frees a place");
  for (let i = MAX_TOKENS_PER_AGENT; i < MAX_TOKENS_PER_CHANNEL; i++) {
    assert.equal((await issue(table, T0, `agent-${i}`, "reader")).result.ok, true, `token ${i}`);
  }
  assert.equal((await issue(table, T0, "agent-last", "reader")).result.refusal.code, "token_limit");
});

test("a second token with a known id is refused and the first one stays", async () => {
  const table = new TokenTable(storage());
  const t = await issue(table, T0, "agent-a", "worker");
  const other = await mintToken();
  const again = table.issue(t.id, other.hash, input("agent-b", "admin"), "x", T0 + 1);
  assert.equal(again.refusal.status, 500);
  assert.equal(table.check(t.id, t.hash, T0 + 2).value.agent, "agent-a");
  assert.equal(table.check(t.id, other.hash, T0 + 2).ok, false);
});

test("the message rate is a count in one minute of broker time", async () => {
  const table = new TokenTable(storage());
  const t = await issue(table, T0, "agent-a", "sender", {
    limits: { ...defaultLimits("sender"), messages_per_minute: 3 },
  });
  for (let i = 0; i < 3; i++) {
    assert.equal(table.sendWait(t.id, 3, T0 + i), 0, `send ${i}`);
    table.countSend(t.id, T0 + i);
  }
  assert.equal(table.sendWait(t.id, 3, T0 + 1000), 59);
  assert.equal(table.sendWait(t.id, 3, T0 + RATE_WINDOW_MS - 1), 1);
  assert.equal(table.sendWait(t.id, 3, T0 + RATE_WINDOW_MS), 0, "a new window");
  table.countSend(t.id, T0 + RATE_WINDOW_MS);
  assert.equal(table.sendWait(t.id, 3, T0 + RATE_WINDOW_MS + 1), 0);
  // A limit of 0 never permits a send.
  assert.ok(table.sendWait(t.id, 0, T0 + 10 * RATE_WINDOW_MS) > 0);
  assert.ok(table.sendWait(t.id, 0, T0 + RATE_WINDOW_MS + 1) > 0);
  // A broker clock that went back starts a new window and does not block for ever.
  assert.equal(table.sendWait(t.id, 3, T0 - 5000), 0);
});

test("an ended token is deleted after 30 days, a live token is not", async () => {
  const store = storage();
  const table = new TokenTable(store);
  const gone = await issue(table, T0, "agent-a", "worker");
  const short = await issue(table, T0, "agent-b", "worker", { ttl_days: 1 });
  const kept = await issue(table, T0, "agent-c", "worker", { ttl_days: 365 });
  table.revoke({ token_id: gone.id }, "x", T0 + 1);
  assert.equal(table.list(T0 + KEEP_ENDED_MS).length, 3);
  const later = table.list(T0 + DAY_MS + KEEP_ENDED_MS + 2);
  assert.deepEqual(
    later.map((t) => t.token_id),
    [kept.id],
  );
  assert.equal(table.check(gone.id, gone.hash, T0 + DAY_MS + KEEP_ENDED_MS + 2).refusal.message, "bad token");
  assert.equal(table.check(short.id, short.hash, T0 + DAY_MS + KEEP_ENDED_MS + 2).ok, false);
});

test("a failed write stores no token", async () => {
  const store = storage();
  const table = new TokenTable(store);
  const minted = await mintToken();
  store.failOn = "INSERT INTO tokens";
  assert.throws(() => table.issue(minted.id, minted.hash, input(), "x", T0), /storage write failed/);
  assert.equal(table.list(T0).length, 0);
  const t = await issue(table, T0, "agent-a", "worker");
  store.failOn = "UPDATE tokens SET revoked_ms";
  assert.throws(() => table.revoke({ all: true }, "x", T0 + 1), /storage write failed/);
  assert.equal(table.check(t.id, t.hash, T0 + 2).ok, true, "the failed revoke changed nothing");
});

test("random issue, revoke and clock steps agree with a model", async () => {
  for (const seed of [1, 7, 2026]) {
    const random = prng(seed);
    const pick = (n) => Math.floor(random() * n);
    const table = new TokenTable(storage());
    const model = new Map();
    const agents = ["a", "b", "c", "d"];
    let now = T0;
    for (let step = 0; step < 300; step++) {
      now += pick(3) === 0 ? pick(2 * DAY_MS) : pick(1000);
      const op = pick(10);
      const ids = [...model.keys()];
      if (op < 4) {
        const agent = agents[pick(agents.length)];
        const ttl = 1 + pick(5);
        const t = await issue(table, now, agent, "worker", { ttl_days: ttl });
        const live = [...model.values()].filter((m) => m.agent === agent && !m.revoked && now < m.expires).length;
        assert.equal(t.result.ok, live < MAX_TOKENS_PER_AGENT, `seed ${seed} step ${step}: issue`);
        if (t.result.ok) model.set(t.id, { hash: t.hash, agent, expires: now + ttl * DAY_MS, revoked: false });
      } else if (op < 6 && ids.length > 0) {
        const id = ids[pick(ids.length)];
        table.revoke({ token_id: id }, "x", now);
        model.get(id).revoked = true;
      } else if (op === 6) {
        const agent = agents[pick(agents.length)];
        table.revoke({ agent }, "x", now);
        for (const m of model.values()) if (m.agent === agent) m.revoked = true;
      } else if (op === 7 && pick(8) === 0) {
        table.revoke({ all: true }, "x", now);
        for (const m of model.values()) m.revoked = true;
      }
      for (const [id, m] of model) {
        const expected = !m.revoked && now < m.expires;
        assert.equal(table.check(id, m.hash, now).ok, expected, `seed ${seed} step ${step}: token of ${m.agent}`);
      }
    }
  }
});
