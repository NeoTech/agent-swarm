// Edge tests of the leak check of NeoTech/agent-swarm#154 (worker/src/token_leaks.ts, gate.ts, channel_admin.ts, operations.ts) from the second review of PR #241: bad URL bytes next to an encoded token, many fake texts, one report for the URL and the body, one transaction for each revoke and its audit entry, and the body read before authentication; node:sqlite units and local Miniflare only.

import assert from "node:assert/strict";
import { test } from "node:test";
import { AuditLog } from "../dist/audit.js";
import { mintToken } from "../dist/auth.js";
import { ChannelAdmin } from "../dist/channel_admin.js";
import { ConsoleDesk } from "../dist/console_desk.js";
import { MessageLog } from "../dist/log.js";
import { Gate } from "../dist/gate.js";
import { LEAK_ACTOR, tokenTexts, urlForms } from "../dist/token_leaks.js";
import { TokenTable } from "../dist/token_table.js";
import { defaultLimits } from "../dist/token_rules.js";
import { send } from "./support/broker.mjs";
import { setup } from "./support/console.mjs";
import { fakeToken, issueToken, listTokens } from "./support/tokens.mjs";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 11, 2);
const CHANNEL = "neotech/camcraft";

/** Each character of `text` as a percent escape. */
const encoded = (text) => [...text].map((c) => `%${c.charCodeAt(0).toString(16).padStart(2, "0")}`).join("");

async function issued(tokens, agent, role) {
  const minted = await mintToken();
  const answer = tokens.issue(
    minted.id,
    minted.hash,
    { agent, role, limits: defaultLimits(role), ttl_days: 30 },
    "x",
    T0,
  );
  assert.equal(answer.ok, true);
  return minted;
}

/** The ChannelAdmin of a channel object on `store`. The console desk makes the tables that the profiles read. */
function leakDesk(store, tokens, audit) {
  new ConsoleDesk(store, new MessageLog(store));
  return new ChannelAdmin(store, new Gate(tokens, audit), audit, null);
}

async function states(mf, secret) {
  const rows = (await listTokens(mf, secret)).body.tokens;
  return (token) => rows.find((row) => row.token_id === token.token_id);
}

test("a bad URL byte next to an encoded token character does not hide the token", () => {
  const token = fakeToken();
  const forms = (query) => urlForms(new URL(`https://x.test/v1/channels/a/b/leases/issue%3A7?${query}`));
  for (const query of [
    `reason=%ff%63${token.slice(1)}`,
    `reason=${encoded(token)}%ff`,
    `reason=%80${encoded(token)}%c3`,
    `x=%zz&y=${encoded(token)}`,
  ])
    assert.deepEqual(tokenTexts(...forms(query)), [token], query);
  // The decode is that of URLSearchParams: the route and the check see the same text.
  const query = `reason=%ff%63${token.slice(1)}`;
  assert.ok(forms(query)[1].includes(new URLSearchParams(query).get("reason")));
});

test("one report: the sender is named on each part, also when its own token is in one of them", async () => {
  const store = storage();
  const tokens = new TokenTable(store);
  const audit = new AuditLog(store);
  const admin = leakDesk(store, tokens, audit);
  const sender = await issued(tokens, "worker-one", "worker");
  const other = await issued(tokens, "worker-two", "worker");
  const own = { id: sender.id, hash: sender.hash };
  const done = admin.seen(
    {
      channel: CHANNEL,
      sender: own,
      parts: [
        { place: "the URL of GET /messages", found: [own] },
        { place: "the body of GET /messages", found: [{ id: other.id, hash: other.hash }] },
      ],
    },
    T0 + 1,
  );
  assert.deepEqual(done.closeTokens, [sender.id, other.id]);
  const whys = audit.entries({ op: "token_revoke" }, T0 + 2).map((entry) => entry.why);
  assert.deepEqual(
    whys.sort(),
    [
      "token seen in the URL of GET /messages sent by worker-one",
      "token seen in the body of GET /messages sent by worker-one",
    ].sort(),
  );
});

test("a storage failure in the audit entry leaves the token live: the revoke and the entry are one transaction", async () => {
  const store = storage();
  const tokens = new TokenTable(store);
  const audit = new AuditLog(store);
  const admin = leakDesk(store, tokens, audit);
  const worker = await issued(tokens, "worker-one", "worker");
  const report = {
    channel: CHANNEL,
    sender: null,
    parts: [{ place: "the body of POST /messages", found: [{ id: worker.id, hash: worker.hash }] }],
  };
  store.failOn = "INSERT INTO audit";
  assert.throws(() => admin.seen(report, T0 + 1), /storage write failed/);
  assert.equal(tokens.check(worker.id, worker.hash, T0 + 2).ok, true, "no revoke without its audit entry");
  assert.deepEqual(admin.seen(report, T0 + 3).closeTokens, [worker.id]);
  assert.equal(audit.entries({ op: "token_revoke" }, T0 + 4).length, 1);
});

test("a bad URL byte next to an encoded live token revokes the token on each route", async (t) => {
  const { mf, secret, call } = await setup(t);
  const worker = await issueToken(mf, secret, "worker-one", "worker");
  const [first, second, third] = await Promise.all(
    ["a-one", "a-two", "a-three"].map((agent) => issueToken(mf, secret, agent, "reader")),
  );
  const released = await call(
    `leases/issue%3A7?reason=%ff%63${first.token.slice(1)}`,
    worker.token,
    undefined,
    "DELETE",
  );
  assert.equal(released.status, 400);
  assert.notEqual((await call(`messages?after=0&x=%ff%63${second.token.slice(1)}`, worker.token)).status, 200);
  assert.notEqual((await call(`messages?after=0&x=${encoded(third.token)}%ff`, worker.token)).status, 200);
  const row = await states(mf, secret);
  for (const leaked of [first, second, third]) assert.equal(row(leaked).state, "revoked");
  assert.equal(row(worker).state, "live");
});

test("each fake token text that fits in a body does not hide a live token", async (t) => {
  const { mf, secret } = await setup(t);
  const worker = await issueToken(mf, secret, "worker-one", "worker");
  const live = await issueToken(mf, secret, "reader-one", "reader");
  // The review found that 32 fake texts hid a live token. 240 is about each text that fits in 16 KiB.
  const padded = `${Array.from({ length: 240 }, fakeToken).join(" ")} ${live.token}`;
  assert.ok(padded.length > 32 * 66 && padded.length < 16 * 1024 - 64);
  assert.notEqual((await send(mf, { to: "all", kind: "msg", body: padded }, { token: worker.token })).status, 201);
  assert.equal((await states(mf, secret))(live).state, "revoked");
});

test("a body over 16 KiB is not read before authentication; an admitted restore body is checked after it", async (t) => {
  const { mf, secret, call } = await setup(t);
  const admin = await issueToken(mf, secret, "admin-one", "admin");
  const reader = await issueToken(mf, secret, "reader-one", "reader");
  const [small, large, refused] = await Promise.all(
    ["a-one", "a-two", "a-three"].map((agent) => issueToken(mf, secret, agent, "reader")),
  );
  const big = (token) => JSON.stringify({ pad: "a".repeat(20 * 1024), note: token.token });
  // A small body of any route is checked before authentication.
  assert.equal((await call("backup/not-a-route", undefined, { note: small.token })).status, 401);
  // A large body of a caller that the channel object does not admit is not scanned (no 8 MiB work for it).
  assert.equal((await call("backup/restore", undefined, big(refused))).status, 401);
  assert.equal((await call("backup/restore", reader.token, big(refused))).status, 403);
  // An admin restore body is checked after the channel object answered.
  assert.equal((await call("backup/restore", admin.token, big(large))).status, 409);
  const row = await states(mf, secret);
  assert.equal(row(small).state, "revoked");
  assert.equal(row(large).state, "revoked");
  assert.equal(row(large).revoke_reason, "token seen in the body of POST /backup sent by admin-one");
  assert.equal(row(refused).state, "live");
  assert.equal(row(admin).state, "live");
});

test("a revoke by the leak check names the leak actor", async (t) => {
  const { mf, secret, call } = await setup(t);
  const worker = await issueToken(mf, secret, "worker-one", "worker");
  const leaked = await issueToken(mf, secret, "reader-one", "reader");
  assert.notEqual((await call(`messages?after=0&x=%ff${encoded(leaked.token)}`, worker.token)).status, 200);
  assert.equal((await states(mf, secret))(leaked).revoked_by, LEAK_ACTOR);
});
