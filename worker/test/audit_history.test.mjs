// Channel audit history for channel admins: retention, filters, token scrubbing, read access and the end reason of a token (NeoTech/agent-swarm#155). Local node:sqlite and workerd through Miniflare only; each credential is made in the test run.

import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { AUDIT_RETENTION_MS, AuditLog, MAX_AUDIT_ENTRIES, auditQueryText, parseAuditQuery } from "../dist/audit.js";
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
  assert.deepEqual(whats({ since: START + DAY }), ["token_revoke", "console_message", "forced_release"]);
  assert.deepEqual(whats({ since: now - 2 * DAY }), ["token_revoke", "console_message"]);
  assert.deepEqual(whats({ agent: "m5-worker-1", op: "token_issue" }), ["token_issue"]);
});

test("the audit query accepts since, agent and op and refuses each other form", () => {
  const now = START + 40 * DAY;
  const floor = now - AUDIT_RETENTION_MS;
  const parse = (text) => parseAuditQuery(new URLSearchParams(text), now);
  assert.deepEqual(parse("").value, {});
  assert.deepEqual(parse("since=7d").value, { since: now - 7 * DAY });
  assert.deepEqual(parse("since=90m").value, { since: now - 90 * 60 * 1000 });
  // An age or a time before the 30 days becomes the start of the 30 days (NeoTech/agent-swarm#160 review).
  for (const old of ["70d", "1667h", "99999d", "2026-12-01", "1970-01-01T00:00Z"])
    assert.deepEqual(parse(`since=${old}`).value, { since: floor }, old);
  assert.deepEqual(parse("since=2027-01-05T10:00Z").value, { since: Date.parse("2027-01-05T10:00Z") });
  assert.deepEqual(parse("agent=m5-worker-1&op=token_revoke").value, { agent: "m5-worker-1", op: "token_revoke" });
  for (const bad of [
    "limit=1",
    "since=0d",
    "since=7w",
    "since=yesterday",
    "since=2026-13-45",
    "since=2026-02-31",
    "since=2026-12-01T24:00Z",
    "since=2026-12-01T10:60Z",
    "since=2026-12-01T10:00",
    "agent=Bad/Agent",
    "agent=all",
    "op=delete",
    "op=token_issue&op=token_revoke",
  ])
    assert.equal(parse(bad).ok, false, bad);
  // The Worker sends an absolute time. The object reads the same filter.
  for (const text of ["", "since=70d", "since=90m", "since=2027-01-05T10:00:00.120Z&agent=a1&op=command"]) {
    const filter = parse(text).value;
    assert.deepEqual(parse(auditQueryText(filter).slice(1)).value, filter, text);
  }
});

test("activity entries never push out the security entries", () => {
  const db = storage();
  const log = new AuditLog(db);
  const security = ["token_issue", "token_revoke", "kill_switch", "profile_set", "token_login", "console_login"];
  for (const [n, what] of security.entries()) log.record("admin secret", what, `security ${n}`, "kept", START + n);
  for (let n = 0; n < MAX_AUDIT_ENTRIES + 10; n++)
    log.record("m5-coord", n % 2 ? "command" : "console_message", `message ${n}`, "", START + 10 + n);
  const now = START + DAY;
  assert.deepEqual(
    security.map((op) => log.entries({ op }, now).length),
    security.map(() => 1),
  );
  const all = log.entries({}, now);
  assert.equal(all.length, MAX_AUDIT_ENTRIES + security.length);
  assert.equal(all[0].target, `message ${MAX_AUDIT_ENTRIES + 9}`);
  assert.equal(all.at(-1).target, "security 0", "the newest first over both tables");
  assert.equal(log.revokeReasons(now).size, 0);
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

test("an admin token finds a revoke by agent; web console logins and the admin secret cannot read the history", async (t) => {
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
  const admin = await issueToken(mf, secret, "audit-admin", "admin", {}, { base });
  const issued = await issueToken(mf, secret, "web-target", "worker", { reason: "for the test" }, { base });
  assert.equal((await revoke(mf, secret, { token_id: issued.token_id, reason: "test done" }, { base })).status, 200);
  const basic = (user, password) => ({
    Authorization: `Basic ${Buffer.from(`${user}:${password}`).toString("base64")}`,
  });
  const bearer = (token) => ({ Authorization: `Bearer ${token}` });
  const read = (headers, query = "") => mf.dispatchFetch(`${base}/audit${query}`, { headers });
  // The target of a revoke by token id has no agent name: the agent filter finds it by the token ids of the agent.
  const answer = await read(bearer(admin.token), "?op=token_revoke&agent=web-target");
  assert.equal(answer.status, 200);
  const body = await answer.text();
  for (const credential of [secret, issued.token, admin.token]) assert.ok(!body.includes(credential));
  assert.deepEqual(
    JSON.parse(body).entries.map(({ what, why }) => [what, why]),
    [["token_revoke", "test done"]],
  );
  // The web console credentials and the admin secret apply to each channel of a shared broker: they get no audit history.
  assert.equal((await read(basic("admin", full))).status, 403);
  assert.equal((await read(basic("viewer", view))).status, 403);
  assert.equal((await read(bearer(secret))).status, 401);
  for (const bad of ["?since=bad", "?since=2026-02-31", "?since=2026-12-01T24:00Z"])
    assert.equal((await read(bearer(admin.token), bad)).status, 400, bad);
  for (const age of ["?since=70d", "?since=1667h", "?since=99999d"])
    assert.equal((await read(bearer(admin.token), age)).status, 200, age);
});
