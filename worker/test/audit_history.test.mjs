// Channel audit history for channel admins: retention, filters, token scrubbing, the web console and the end reason of a token (NeoTech/agent-swarm#155). Local node:sqlite and workerd through Miniflare only; each credential is made in the test run.

import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { AUDIT_RETENTION_MS, AuditLog, auditQueryText, parseAuditQuery } from "../dist/audit.js";
import { Gate } from "../dist/gate.js";
import { TokenTable } from "../dist/token_table.js";
import { startBroker } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";
import { fakeToken, issueToken, newAdminSecret, revoke } from "./support/tokens.mjs";

const DAY = 24 * 60 * 60 * 1000;
const START = Date.parse("2026-12-01T00:00:00Z");
const githubToken = () => `ghp_${randomBytes(24).toString("hex")}`;

test("an audit entry never stores or prints a token value", () => {
  const db = storage();
  const log = new AuditLog(db);
  const token = fakeToken();
  const github = githubToken();
  const line = log.record(
    `agent (token ${token})`,
    "token_revoke",
    `target ${github}`,
    `why ${token} and ${github}`,
    START,
  );
  for (const secret of [token, github]) assert.ok(!line.includes(secret), "the log line has no token");
  const stored = db.sql
    .exec("SELECT entry FROM audit_entries")
    .toArray()
    .map((row) => row.entry)
    .join("\n");
  for (const secret of [token, github]) assert.ok(!stored.includes(secret), "the stored entry has no token");
  const [entry] = log.entries({}, START);
  assert.equal(entry.who, "agent (token <token>)");
  assert.equal(entry.target, "target <token>");
  assert.equal(entry.why, "why <token> and <token>");
});

test("the history hides entries older than 30 days and deletes them on later writes", () => {
  const db = storage();
  const log = new AuditLog(db);
  log.record("agent-a", "forced_release", "lease issue:1 of agent-b", "old", START);
  log.record("agent-a", "forced_release", "lease issue:2 of agent-b", "new", START + 20 * DAY);
  const later = START + AUDIT_RETENTION_MS + DAY;
  assert.deepEqual(
    log.entries({}, later).map((entry) => entry.why),
    ["new"],
  );
  log.record("agent-a", "forced_release", "lease issue:3 of agent-b", "newest", later);
  const kept = db.sql.exec("SELECT entry FROM audit_entries").toArray();
  assert.equal(kept.length, 2, "the expired entry is deleted");
});

test("the history filters by time, agent and operation", () => {
  const log = new AuditLog(storage());
  log.record("admin secret", "token_issue", "token 0123456789abcdef (worker) for m5-worker-1", "", START);
  log.record(
    "m5-coord (token 1111111111111111)",
    "forced_release",
    "lease issue:7 of m5-worker-1",
    "stuck",
    START + DAY,
  );
  log.record("web-console:alice", "console_message", "message 4 to all", "operator message", START + 2 * DAY);
  log.record("admin secret", "token_revoke", "each token of m5-worker-10: 1 revoked", "gone", START + 3 * DAY);
  const now = START + 4 * DAY;
  const whats = (filter) => log.entries(filter, now).map((entry) => entry.what);
  assert.deepEqual(whats({}), ["token_revoke", "console_message", "forced_release", "token_issue"]);
  assert.deepEqual(whats({ agent: "m5-worker-1" }), ["forced_release", "token_issue"]);
  assert.deepEqual(whats({ agent: "m5-coord" }), ["forced_release"]);
  assert.deepEqual(whats({ agent: "web-console-alice" }), ["console_message"]);
  assert.deepEqual(whats({ op: "forced_release" }), ["forced_release"]);
  assert.deepEqual(whats({ since: { at: START + DAY } }), ["token_revoke", "console_message", "forced_release"]);
  assert.deepEqual(whats({ since: { ago: 48 * 60 * 60 * 1000 } }), ["token_revoke", "console_message"]);
  assert.deepEqual(whats({ agent: "m5-worker-1", op: "token_issue" }), ["token_issue"]);
});

test("the audit query accepts since, agent and op and refuses each other form", () => {
  const parse = (text) => parseAuditQuery(new URLSearchParams(text));
  assert.deepEqual(parse("").value, {});
  assert.deepEqual(parse("since=7d").value, { since: { ago: 7 * DAY } });
  assert.deepEqual(parse("since=2026-12-01T10:00Z").value, { since: { at: Date.parse("2026-12-01T10:00Z") } });
  assert.deepEqual(parse("since=2026-12-01").value, { since: { at: START } });
  assert.deepEqual(parse("agent=m5-worker-1&op=token_revoke").value, { agent: "m5-worker-1", op: "token_revoke" });
  for (const bad of [
    "limit=1",
    "since=0d",
    "since=7w",
    "since=yesterday",
    "since=2026-13-45",
    "agent=Bad/Agent",
    "agent=all",
    "op=delete",
    "op=token_issue&op=token_revoke",
  ])
    assert.equal(parse(bad).ok, false, bad);
  for (const text of ["", "since=90m", "since=2026-12-01T10:00:00.000Z&agent=a1&op=command"]) {
    const filter = parse(text).value;
    assert.deepEqual(parseAuditQuery(new URLSearchParams(auditQueryText(filter).slice(1))).value, filter, text);
  }
});

test("the token list says why a token ended", () => {
  const db = storage();
  const audit = new AuditLog(db);
  const gate = new Gate(new TokenTable(db), audit);
  const caller = { agent: "", role: "admin", token: null, expires: null, limits: null, actor: "admin secret" };
  const channel = "example/audit";
  const issue = (id, agent) =>
    gate.desk(
      "/tokens/issue",
      { channel, id, hash: "a".repeat(63) + id.slice(-1), input: { agent, role: "worker", ttl_days: 1 } },
      caller,
      START,
    );
  for (const [id, agent] of [
    ["000000000000000a", "expires-1"],
    ["000000000000000b", "revoked-1"],
    ["000000000000000c", "revoked-2"],
    ["000000000000000d", "live-1"],
  ])
    assert.equal(issue(id, agent).response.status, 201);
  const revokeOne = (token_id, reason) =>
    gate.desk("/tokens/revoke", { channel, target: { token_id, ...(reason ? { reason } : {}) } }, caller, START + 1);
  assert.equal(revokeOne("000000000000000b", "the session ended").response.status, 200);
  assert.equal(revokeOne("000000000000000c").response.status, 200);
  return gate
    .desk("/tokens/list", null, caller, START + DAY)
    .response.json()
    .then(({ tokens }) => {
      const byAgent = Object.fromEntries(tokens.map((token) => [token.agent, token]));
      assert.equal(byAgent["expires-1"].ended, "expired");
      assert.equal(byAgent["revoked-1"].ended, "revoked by admin secret");
      assert.equal(byAgent["revoked-1"].revoke_reason, "the session ended");
      assert.equal(byAgent["revoked-2"].ended, "revoked by admin secret");
      assert.equal(byAgent["revoked-2"].revoke_reason, undefined);
    });
});

test("a full-details web console reads the audit history and a view-only console cannot", async (t) => {
  const full = randomBytes(32).toString("hex");
  const view = randomBytes(32).toString("hex");
  const secret = newAdminSecret();
  const hash = (user, password) => `${user}:${createHash("sha256").update(password).digest("hex")}`;
  const mf = await startBroker({
    devAuth: false,
    bindings: {
      COOR_ADMIN_SECRET: secret,
      COOR_WEB_CONSOLE_AUTH: hash("admin", full),
      COOR_WEB_CONSOLE_VIEW: hash("viewer", view),
    },
  });
  t.after(() => mf.dispose());
  const base = "https://localhost/v1/channels/example/web-audit";
  const issued = await issueToken(mf, secret, "web-target", "worker", { reason: "for the test" }, { base });
  assert.equal((await revoke(mf, secret, { token_id: issued.token_id, reason: "test done" }, { base })).status, 200);
  const basic = (user, password) => ({
    Authorization: `Basic ${Buffer.from(`${user}:${password}`).toString("base64")}`,
  });
  const read = (headers, query = "") => mf.dispatchFetch(`${base}/audit${query}`, { headers });
  const answer = await read(basic("admin", full), "?op=token_revoke&agent=web-target");
  assert.equal(answer.status, 200);
  const body = await answer.text();
  for (const credential of [secret, issued.token, full, view]) assert.ok(!body.includes(credential));
  const { entries } = JSON.parse(body);
  assert.deepEqual(
    entries.map(({ what, why }) => [what, why]),
    [["token_revoke", "test done"]],
  );
  assert.equal((await read(basic("viewer", view))).status, 403);
  assert.equal((await read(basic("admin", "wrong"))).status, 401);
  assert.equal((await read(basic("admin", full), "?since=bad")).status, 400);
});
