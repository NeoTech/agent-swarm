// Tests of the leak check of NeoTech/agent-swarm#154 (worker/src/token_leaks.ts, gate.ts): a console send leaves no token in a log, and a live token in a request is revoked with its place; node:sqlite units and local Miniflare only.

import assert from "node:assert/strict";
import { test } from "node:test";
import { AuditLog } from "../dist/audit.js";
import { mintToken } from "../dist/auth.js";
import { Gate } from "../dist/gate.js";
import { LEAK_ACTOR, MAX_SEEN, parseSeenReport, tokenTexts } from "../dist/token_leaks.js";
import { TokenTable } from "../dist/token_table.js";
import { defaultLimits } from "../dist/token_rules.js";
import { openStream, replay, send } from "./support/broker.mjs";
import { channel, consoleLogin, setup } from "./support/console.mjs";
import { fakeToken, issueToken, listTokens, revoke } from "./support/tokens.mjs";
import { waitForLog } from "./support/wait.mjs";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 11, 2);
const CHANNEL = "neotech/camcraft";
const PLACE = "the body of POST /messages";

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

test("the scan finds each token text once, also after a JSON escape, with no cap on the count", async () => {
  const a = fakeToken();
  const b = fakeToken();
  assert.deepEqual(tokenTexts(`x ${a} y ${a}`, `${b}`), [a, b]);
  assert.deepEqual(tokenTexts("coor1.short.text", "gho_abcdefabcdefabcdefabcdef"), []);
  const escaped = JSON.stringify({ body: `\\u0063${a.slice(1)}` }).replaceAll("\\\\", "\\");
  assert.deepEqual(tokenTexts(JSON.stringify(JSON.parse(escaped))), [a]);
  const many = Array.from({ length: MAX_SEEN + 3 }, fakeToken).join(" ");
  assert.equal(tokenTexts(many).length, MAX_SEEN + 3);
});

test("the channel object refuses a leak report of a bad form", async () => {
  const token = await mintToken();
  const found = [{ id: token.id, hash: token.hash }];
  const part = (place, list = found) => ({ place, found: list });
  const good = { channel: CHANNEL, sender: null, parts: [part(PLACE), part("the URL of POST /messages")] };
  assert.deepEqual(parseSeenReport(good), good);
  for (const bad of [
    null,
    [],
    { ...good, parts: [part(`the body of POST /messages ${token.token}`)] },
    { ...good, parts: [part("anything else")] },
    { ...good, parts: [] },
    { ...good, parts: [part(PLACE), part(PLACE), part(PLACE)] },
    { ...good, parts: [part(PLACE, [])] },
    { ...good, parts: [part(PLACE, Array(MAX_SEEN + 1).fill(found[0]))] },
    { ...good, parts: [part(PLACE, Array(MAX_SEEN).fill(found[0])), part(PLACE)] },
    { ...good, parts: [part(PLACE, [{ id: "x", hash: token.hash }])] },
    { ...good, sender: { id: token.id } },
    { ...good, channel: "no channel" },
  ])
    assert.equal(parseSeenReport(bad), null, JSON.stringify(bad));
});

test("a live token is revoked with the leak actor and the place; a wrong hash changes nothing", async () => {
  const store = storage();
  const tokens = new TokenTable(store);
  const audit = new AuditLog(store);
  const gate = new Gate(tokens, audit);
  const worker = await issued(tokens, "worker-one", "worker");
  const sender = await issued(tokens, "gh-123.console", "console");
  const forged = { id: worker.id, hash: "0".repeat(64) };
  const none = gate.seen({ channel: CHANNEL, sender: null, parts: [{ place: PLACE, found: [forged] }] }, T0);
  assert.deepEqual(await none.response.json(), { revoked: [] });
  assert.equal(none.auditLine, undefined);
  assert.equal(tokens.check(worker.id, worker.hash, T0).ok, true);
  const report = {
    channel: CHANNEL,
    sender: { id: sender.id, hash: sender.hash },
    parts: [{ place: PLACE, found: [{ id: worker.id, hash: worker.hash }] }],
  };
  const done = gate.seen(report, T0 + 1);
  assert.deepEqual(done.closeTokens, [worker.id]);
  assert.equal(tokens.check(worker.id, worker.hash, T0 + 2).refusal.message, "the token is revoked");
  const [entry] = audit.entries({ op: "token_revoke" }, T0 + 2);
  assert.equal(entry.who, LEAK_ACTOR);
  assert.equal(entry.why, "token seen in the body of POST /messages sent by gh-123.console");
  assert.ok(!done.auditLine.includes(worker.token) && !done.auditLine.includes(worker.hash));
  // A second report of the same token is no new revoke and no new entry.
  assert.deepEqual(gate.seen(report, T0 + 3).closeTokens, []);
  // A sender with a wrong hash is not named.
  const other = await issued(tokens, "worker-two", "worker");
  gate.seen(
    { ...report, sender: forged, parts: [{ place: PLACE, found: [{ id: other.id, hash: other.hash }] }] },
    T0 + 4,
  );
  assert.equal(audit.entries({ op: "token_revoke" }, T0 + 5)[0].why, `token seen in ${PLACE}`);
});

test("a console message to an agent leaves no token in a log, an answer, a stream or the audit history", async (t) => {
  const { mf, secret, call, login, lines, githubToken } = await setup(t);
  const session = await consoleLogin(login);
  const worker = await issueToken(mf, secret, "worker-one", "worker");
  const stream = await openStream(mf, { token: worker.token, subscribe: 0 });
  const texts = [];
  const sent = await send(mf, { to: "worker-one", kind: "msg", body: "please take issue 7" }, { token: session.token });
  assert.equal(sent.status, 201);
  texts.push(await sent.text());
  await stream.until((frames) => frames.some((f) => f.body === "please take issue 7"), "the message");
  texts.push(JSON.stringify(stream.frames));
  texts.push(await (await call("console?after=0", session.token)).text());
  texts.push(await (await call("audit", session.token)).text());
  texts.push(JSON.stringify((await replay(mf, "?after=0", { token: worker.token })).body));
  texts.push(JSON.stringify((await listTokens(mf, secret)).body));
  // A revoke writes the last log line of this test: wait for it, not a fixed time (issue #223).
  const marker = await issueToken(mf, secret, "marker", "reader");
  await revoke(mf, secret, { token_id: marker.token_id, reason: "end of the leak test" });
  texts.push(await waitForLog(() => lines.join(""), "end of the leak test", "the marker revoke"));
  const all = texts.join("\n");
  for (const value of [session.token, worker.token, githubToken, secret])
    assert.ok(!all.includes(value), "no token or secret in any output");
  assert.equal(stream.closeCode(), null, "a good message revokes nothing");
  stream.close();
});

test("a live agent token in a console message is revoked at once and the audit line names the place", async (t) => {
  const { mf, secret, login, lines } = await setup(t);
  const session = await consoleLogin(login);
  const worker = await issueToken(mf, secret, "worker-one", "worker");
  const stream = await openStream(mf, { token: worker.token, subscribe: 0 });
  const pasted = await send(mf, { to: "all", kind: "msg", body: `use ${worker.token}` }, { token: session.token });
  assert.equal(pasted.status, 400);
  assert.ok(!(await pasted.text()).includes(worker.token));
  await stream.until(() => stream.closeCode() !== null, "the stream of the revoked token closes");
  const refused = await replay(mf, "?after=0", { token: worker.token });
  assert.equal(refused.status, 401);
  const row = (await listTokens(mf, secret)).body.tokens.find((token) => token.token_id === worker.token_id);
  assert.equal(row.state, "revoked");
  assert.equal(row.revoked_by, LEAK_ACTOR);
  assert.equal(row.revoke_reason, `token seen in the body of POST /messages sent by ${session.agent}`);
  const text = await waitForLog(() => lines.join(""), "token seen in the body", "the leak audit line");
  assert.ok(!text.includes(worker.token) && !text.includes(session.token));
  // The console session that sent the text stays live.
  assert.equal((await send(mf, { to: "all", kind: "msg", body: "still here" }, { token: session.token })).status, 201);
});

test("a console token in a URL ends the session and the console says why", async (t) => {
  const { mf, secret, call, login } = await setup(t);
  const session = await consoleLogin(login);
  const worker = await issueToken(mf, secret, "worker-one", "worker");
  const query = await replay(mf, `?after=0&note=${encodeURIComponent(session.token)}`, { token: worker.token });
  assert.equal(query.status, 400);
  const ended = await call("console?after=0", session.token);
  assert.equal(ended.status, 401);
  assert.equal(
    (await ended.json()).error.message,
    `session ended: revoked by ${LEAK_ACTOR}: token seen in the URL of GET /messages sent by worker-one`,
  );
});

test("a JSON escape or another route does not hide a token, and a text that is not a live token revokes nothing", async (t) => {
  const { mf, secret, call, login } = await setup(t);
  const session = await consoleLogin(login);
  const worker = await issueToken(mf, secret, "worker-one", "worker");
  const reader = await issueToken(mf, secret, "reader-one", "reader");
  const fake = fakeToken();
  assert.equal((await send(mf, { to: "all", kind: "msg", body: fake }, { token: session.token })).status, 400);
  const lease = await call("leases", worker.token, { key: `issue:${fake}`, kind: "work", modules: [] });
  assert.equal(lease.status, 400);
  const before = (await listTokens(mf, secret)).body.tokens;
  assert.ok(
    before.every((token) => token.state === "live"),
    "a token that the broker never issued revokes nothing",
  );
  const escaped = `{"to":"all","kind":"msg","nonce":"leak-escape-1","body":"\\u0063${reader.token.slice(1)}"}`;
  assert.equal((await send(mf, escaped, { token: session.token })).status, 400);
  const heartbeat = await call("heartbeat", worker.token, `{"note":"${session.token}"}`);
  assert.notEqual(heartbeat.status, 200);
  const after = (await listTokens(mf, secret)).body.tokens;
  const state = (id) => after.find((token) => token.token_id === id).state;
  assert.equal(state(reader.token_id), "revoked");
  assert.equal(state(session.token_id), "revoked");
  assert.equal(state(worker.token_id), "live");
});

test("fake token texts, a bad URL escape or an unusual method do not hide a live token", async (t) => {
  const { mf, secret, call } = await setup(t);
  const worker = await issueToken(mf, secret, "worker-one", "worker");
  const [first, second, third] = await Promise.all(
    ["a-one", "a-two", "a-three"].map((agent) => issueToken(mf, secret, agent, "reader")),
  );
  // Nine fake texts before the live one: the review of #154 found that a cap of 8 hid it.
  const padded = `${Array.from({ length: 9 }, fakeToken).join(" ")} ${first.token}`;
  assert.equal((await send(mf, { to: "all", kind: "msg", body: padded }, { token: worker.token })).status, 400);
  // A bad escape (%zz) before a percent-encoded token.
  const encoded = [...second.token].map((c) => `%${c.charCodeAt(0).toString(16).padStart(2, "0")}`).join("");
  assert.equal((await call(`messages?bad=%zz&after=0&x=${encoded}`, worker.token)).status, 400);
  const odd = await mf.dispatchFetch(`${channel}/messages`, {
    method: "PROPFIND",
    headers: { Authorization: `Bearer ${worker.token}`, "Content-Type": "application/json" },
    body: JSON.stringify({ note: third.token }),
  });
  assert.notEqual(odd.status, 200);
  const rows = (await listTokens(mf, secret)).body.tokens;
  const row = (id) => rows.find((token) => token.token_id === id);
  for (const leaked of [first, second, third]) assert.equal(row(leaked.token_id).state, "revoked");
  assert.equal(row(third.token_id).revoke_reason, "token seen in the body of OTHER /messages sent by worker-one");
  assert.equal(row(worker.token_id).state, "live");
});
