// Console expiry and inbox paging on in-memory SQLite with a test clock; Cloudflare SQLite docs and docs/console.md.

import assert from "node:assert/strict";
import { test } from "node:test";
import { AuditLog } from "../dist/audit.js";
import { mintToken } from "../dist/auth.js";
import { ConsoleDesk } from "../dist/console_desk.js";
import { Gate } from "../dist/gate.js";
import { MessageLog } from "../dist/log.js";
import { LeaseTable } from "../dist/lease_table.js";
import { LoginDesk } from "../dist/login_desk.js";
import { RETENTION_MS } from "../dist/protocol.js";
import { TokenTable } from "../dist/token_table.js";
import { defaultLimits } from "../dist/token_rules.js";
import { storage } from "./support/sqlite.mjs";

const NOW = Date.UTC(2026, 10, 30);
const caller = { agent: "agent-a", role: "worker", token: null, expires: null, limits: null, actor: "test" };
const input = (body, to = "agent-a") => ({ channel: "example/repo", from: "agent-b", to, body, nonce: null });

function inboxFixture() {
  const store = storage();
  const log = new MessageLog(store);
  return { store, log, desk: new ConsoleDesk(store, log) };
}

test("inbox pages stay unread until acknowledgment, survive object recreation and never skip a page", async () => {
  const { store, log, desk } = inboxFixture();
  for (let i = 1; i <= 105; i++) {
    log.append(input(`message ${i}`), NOW + i);
    // Unrelated messages must not consume the 100-message inbox page.
    log.append(input(`other ${i}`, "agent-c"), NOW + i);
  }
  const first = await desk.inbox(caller, new URLSearchParams(), null, NOW + 1000).json();
  assert.equal(first.messages.length, 100);
  assert.equal(first.messages[0].seq, 1);
  assert.equal(first.messages[99].seq, 199);
  assert.equal(first.through, 199);
  assert.equal(first.read_through, 0);
  const restarted = new ConsoleDesk(store, new MessageLog(store));
  const retry = await restarted.inbox(caller, new URLSearchParams(), null, NOW + 1001).json();
  assert.deepEqual(
    retry.messages.map((message) => message.seq),
    first.messages.map((message) => message.seq),
  );
  assert.equal(restarted.inbox(caller, new URLSearchParams(), { through: 200 }, NOW + 1002).status, 400);
  assert.equal(restarted.inbox(caller, new URLSearchParams(), { through: first.through }, NOW + 1002).status, 200);
  const second = await restarted.inbox(caller, new URLSearchParams(), null, NOW + 1003).json();
  assert.deepEqual(
    second.messages.map((message) => message.seq),
    [201, 203, 205, 207, 209],
  );
  assert.equal(second.through, 210);
  assert.equal(second.read_through, 199);
  assert.equal(restarted.inbox(caller, new URLSearchParams(), { through: second.through }, NOW + 1004).status, 200);
  const empty = await restarted.inbox(caller, new URLSearchParams(), null, NOW + 1005).json();
  assert.equal(empty.messages.length, 0);
  assert.equal(empty.read_through, 210);
});

test("inbox retention reports an expired unread prefix and preserves the next direct message", async () => {
  const { log, desk } = inboxFixture();
  log.append(input("expired direct message"), NOW);
  log.append(input("current direct message"), NOW + RETENTION_MS);
  const result = await desk.inbox(caller, new URLSearchParams(), null, NOW + RETENTION_MS + 1).json();
  assert.deepEqual(result.gap, { from: 1, to: 1 });
  assert.deepEqual(
    result.messages.map((message) => message.seq),
    [2],
  );
  assert.equal(desk.pendingAfter(caller.agent, NOW + RETENTION_MS + 1), 1);
  assert.equal(
    desk.inbox(caller, new URLSearchParams(), { through: result.through }, NOW + RETENTION_MS + 1).status,
    200,
  );
  assert.equal(desk.pendingAfter(caller.agent, NOW + RETENTION_MS + 1), undefined);
});

test("inbox acknowledgment rejects invalid fields and cannot change another agent's mark", async () => {
  const { log, desk } = inboxFixture();
  log.append(input("for a"), NOW);
  await desk.inbox(caller, new URLSearchParams(), null, NOW + 1).json();
  for (const body of [
    {},
    { through: -1 },
    { through: 0.5 },
    { through: "1" },
    { through: 2 },
    { through: 1, agent: "agent-b" },
    [],
    "invalid",
  ]) {
    assert.equal(desk.inbox(caller, new URLSearchParams(), body, NOW + 1).status, 400);
  }
  const other = { ...caller, agent: "agent-c" };
  assert.equal(desk.inbox(other, new URLSearchParams(), { through: 1 }, NOW + 1).status, 400);
  const result = await desk.inbox(caller, new URLSearchParams(), null, NOW + 1).json();
  assert.equal(result.read_through, 0);
  assert.equal(result.messages.length, 1);
});

test("OAuth console tokens expire after fifteen minutes and have a send rate limit", async () => {
  const store = storage();
  const tokens = new TokenTable(store);
  const audit = new AuditLog(store);
  const login = new LoginDesk(store.sql, tokens, audit);
  assert.equal(login.configure({ login: "on" }).status, 200);
  const minted = await mintToken();
  const result = login.handle(
    "/login/issue",
    {
      channel: "example/repo",
      account: 123,
      login: "ExampleUser",
      role: "console",
      permission: "admin",
      id: minted.id,
      hash: minted.hash,
    },
    NOW,
  );
  assert.equal(result.response.status, 201);
  const issued = await result.response.json();
  assert.equal(issued.role, "console");
  assert.equal(Date.parse(issued.expires_at), NOW + 15 * 60_000);
  const gate = new Gate(tokens, audit);
  const header = JSON.stringify({ kind: "token", id: minted.id, hash: minted.hash });
  const admitted = gate.admit(header, "console", NOW);
  assert.equal(admitted.ok, true);
  for (let i = 0; i < issued.limits.messages_per_minute; i++) {
    assert.equal(gate.sendRefusal(admitted.value, 5, NOW), null);
    gate.sent(admitted.value, NOW);
  }
  assert.equal(gate.sendRefusal(admitted.value, 5, NOW).refusal.status, 429);
  assert.equal(gate.sendRefusal(admitted.value, 5, NOW + 60_000), null);
  assert.equal(gate.admit(header, "console", NOW + 15 * 60_000 - 1).ok, true);
  const expired = gate.admit(header, "console", NOW + 15 * 60_000);
  assert.equal(expired.ok, false);
  assert.equal(expired.refusal.status, 401);
  for (const action of ["lease", "force_release", "admin", "recover"]) {
    const refused = gate.admit(header, action, NOW);
    assert.equal(refused.ok, false);
    assert.equal(refused.refusal.status, 403);
  }
});

test("a live legacy agent name cannot become the console sender identity", async () => {
  const store = storage();
  const tokens = new TokenTable(store);
  const audit = new AuditLog(store);
  const login = new LoginDesk(store.sql, tokens, audit);
  assert.equal(login.configure({ login: "on" }).status, 200);
  const legacy = await mintToken();
  const issued = tokens.issue(
    legacy.id,
    legacy.hash,
    {
      agent: "gh-123.console",
      role: "worker",
      ttl_days: 30,
      limits: defaultLimits("worker"),
    },
    "github:ExampleUser",
    NOW,
  );
  assert.equal(issued.ok, true);
  const minted = await mintToken();
  const request = {
    channel: "example/repo",
    account: 123,
    login: "ExampleUser",
    role: "console",
    permission: "admin",
    id: minted.id,
    hash: minted.hash,
  };
  const blocked = login.handle("/login/issue", request, NOW);
  assert.equal(blocked.response.status, 409);
  assert.equal(tokens.check(minted.id, minted.hash, NOW).ok, false);
  tokens.revoke({ token_id: legacy.id }, "test revoke", NOW + 1);
  const allowed = login.handle("/login/issue", request, NOW + 2);
  assert.equal(allowed.response.status, 201);
  assert.equal((await allowed.response.json()).agent, "gh-123.console");
});

// #214 finding 4: a console refresh that fails keeps the old session, and a revoked manual row frees the name.
async function consoleFixture() {
  const store = storage();
  const tokens = new TokenTable(store);
  const login = new LoginDesk(store.sql, tokens, new AuditLog(store));
  assert.equal(login.configure({ login: "on" }).status, 200);
  const request = async (extra = {}) => {
    const minted = await mintToken();
    const body = { channel: "example/repo", account: 123, login: "ExampleUser", permission: "admin", ...extra };
    return { minted, body: { ...body, id: minted.id, hash: minted.hash } };
  };
  const manual = async (issuedBy, agent = "gh-123.console") => {
    const minted = await mintToken();
    const row = { agent, role: "worker", ttl_days: 30, limits: defaultLimits("worker") };
    assert.equal(tokens.issue(minted.id, minted.hash, row, issuedBy, NOW).ok, true);
    return minted;
  };
  const start = async () => {
    const { minted, body } = await request({ role: "console" });
    assert.equal(login.handle("/login/issue", body, NOW).response.status, 201);
    return minted;
  };
  return { tokens, login, request, manual, start };
}

test("a console refresh that fails keeps the old session live", async () => {
  const { tokens, login, request, manual, start } = await consoleFixture();
  const old = await start();
  // A live manual row with the console name makes the refresh fail after the access checks.
  const legacy = await manual("admin");
  const { minted, body } = await request({ refresh: { id: old.id, hash: old.hash } });
  const failed = login.handle("/login/issue", body, NOW + 1);
  assert.equal(failed.response.status, 409);
  assert.equal(tokens.check(minted.id, minted.hash, NOW + 1).ok, false, "no new token");
  assert.equal(tokens.check(old.id, old.hash, NOW + 1).ok, true, "the old session stays live");
  // When the conflict is gone, the same refresh issues the new token and only then ends the old one.
  tokens.revoke({ token_id: legacy.id }, "test revoke", NOW + 2);
  const retry = await request({ refresh: { id: old.id, hash: old.hash } });
  const done = login.handle("/login/issue", retry.body, NOW + 3);
  assert.equal(done.response.status, 201);
  assert.equal((await done.response.json()).agent, "gh-123.console");
  assert.equal(tokens.check(retry.minted.id, retry.minted.hash, NOW + 3).ok, true);
  assert.equal(tokens.check(old.id, old.hash, NOW + 3).ok, false, "the refresh ends the old session");
});

test("a console refresh refused by the token limit keeps the old session live", async () => {
  const { tokens, login, request, start } = await consoleFixture();
  const sessions = [];
  for (let i = 0; i < 8; i++) sessions.push(await start());
  const old = sessions[0];
  const { minted, body } = await request({ refresh: { id: old.id, hash: old.hash } });
  const refused = login.handle("/login/issue", body, NOW + 1);
  assert.equal(refused.response.status, 409);
  assert.equal((await refused.response.json()).error.code, "token_limit");
  assert.equal(tokens.check(minted.id, minted.hash, NOW + 1).ok, false);
  assert.equal(tokens.check(old.id, old.hash, NOW + 1).ok, true, "the old session stays live");
});

test("a revoked manual row does not block the console name", async () => {
  const { tokens, login, request, manual } = await consoleFixture();
  const legacy = await manual("admin");
  tokens.revoke({ token_id: legacy.id }, "test revoke", NOW + 1);
  const { body } = await request({ role: "console" });
  const answer = login.handle("/login/issue", body, NOW + 2);
  assert.equal(answer.response.status, 201);
  assert.equal((await answer.response.json()).agent, "gh-123.console");
});

// #214 review note: a live manual row holds the login name; an expired one does not.
test("a live manual row blocks a GitHub login with its name and an expired row does not", async () => {
  const { tokens, login, request, manual } = await consoleFixture();
  const legacy = await manual("admin", "gh-123");
  const first = await request();
  const blocked = login.handle("/login/issue", first.body, NOW + 1);
  assert.equal(blocked.response.status, 409);
  const error = (await blocked.response.json()).error;
  assert.deepEqual([error.code, error.message], ["agent_conflict", "this agent name is already in use"]);
  assert.equal(tokens.check(first.minted.id, first.minted.hash, NOW + 1).ok, false, "no new token");
  // After 30 days the manual row is expired but not purged: it no longer holds the name.
  const later = NOW + 31 * 86_400_000;
  assert.equal(tokens.check(legacy.id, legacy.hash, later).ok, false);
  const second = await request();
  const allowed = login.handle("/login/issue", second.body, later);
  assert.equal(allowed.response.status, 201);
  assert.equal((await allowed.response.json()).agent, "gh-123");
});

test("another GitHub account cannot refresh a console session", async () => {
  const { tokens, login, request, start } = await consoleFixture();
  const old = await start();
  const { minted, body } = await request({ account: 456, refresh: { id: old.id, hash: old.hash } });
  const refused = login.handle("/login/issue", body, NOW + 1);
  assert.equal(refused.response.status, 403);
  assert.equal((await refused.response.json()).error.code, "github_access");
  assert.equal(tokens.check(minted.id, minted.hash, NOW + 1).ok, false);
  assert.equal(tokens.check(old.id, old.hash, NOW + 1).ok, true);
});

// Issue #162: the three token_state cases, computed by the broker from the tokens table at the broker time.
test("console snapshot token_state is live, ended or none by the tokens of each agent", async () => {
  const store = storage();
  const tokens = new TokenTable(store);
  // The snapshot reads the leases table, so the lease table must exist.
  new LeaseTable(store, {}, () => "unused");
  const desk = new ConsoleDesk(store, new MessageLog(store));
  const issue = async (agent, ttlDays) => {
    const minted = await mintToken();
    const result = tokens.issue(
      minted.id,
      minted.hash,
      { agent, role: "worker", ttl_days: ttlDays, limits: defaultLimits("worker") },
      "test",
      NOW,
    );
    assert.equal(result.ok, true);
    return minted.id;
  };
  await issue("mixed", 30);
  const revoked = await issue("mixed", 30);
  assert.ok(tokens.revoke({ token_id: revoked }, "test revoke", NOW + 1));
  await issue("expired", 1);
  const gone = await issue("gone", 30);
  assert.ok(tokens.revoke({ token_id: gone }, "test revoke", NOW + 1));
  for (const agent of ["mixed", "expired", "gone", "broker"]) desk.seen(agent, "worker", NOW + 2);
  const states = (now) =>
    Object.fromEntries(desk.snapshot(0, [], now, false).agents.map((agent) => [agent.agent_id, agent.token_state]));
  // One live and one revoked token give live; an expired token or only a revoked token gives ended; no token row gives none.
  assert.deepEqual(states(NOW + 2 * 86_400_000), { mixed: "live", expired: "ended", gone: "ended", broker: "none" });
  // The expiry uses the broker clock: before it, the one-day token is still live.
  assert.equal(states(NOW + 3)["expired"], "live");
});
