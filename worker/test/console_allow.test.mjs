// Unit tests of the console allow-list of NeoTech/agent-swarm#121 (worker/src/console_allow.ts, login_desk.ts, console_sessions.ts) on node:sqlite with a test clock and a fake GitHub check.

import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { test } from "node:test";
import { AuditLog } from "../dist/audit.js";
import { mintToken } from "../dist/auth.js";
import { seal, sealKey } from "../dist/console_seal.js";
import { MAX_CONSOLE_ALLOW, ConsoleAllowList, consolePermits } from "../dist/console_allow.js";
import { CHECK_ACTOR, CONSOLE_CHECK_MS, ConsoleSessions } from "../dist/console_sessions.js";
import { Gate } from "../dist/gate.js";
import { LoginDesk } from "../dist/login_desk.js";
import { TokenTable } from "../dist/token_table.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 11, 2);
const MINUTE = 60_000;
const CHANNEL = "neotech/camcraft";
const ADMIN = { agent: "", role: "admin", token: null, expires: null, limits: null, actor: "admin secret" };
const CHANNEL_ADMIN = { ...ADMIN, agent: "ops", role: "channel-admin", actor: "ops (token 0123456789abcdef)" };

function setup() {
  const store = storage();
  const tokens = new TokenTable(store);
  const audit = new AuditLog(store);
  const github = { calls: 0, answer: { ok: true, value: { id: 123, login: "ExampleUser", permission: "push" } } };
  const verify = async () => {
    github.calls++;
    return github.answer;
  };
  const sessions = new ConsoleSessions(store, tokens, audit, verify);
  const gate = new Gate(tokens, audit, undefined, sessions);
  const desk = new LoginDesk(store.sql, tokens, audit, undefined, sessions);
  assert.equal(desk.configure({ login: "on" }).status, 200);
  const list = new ConsoleAllowList(store, audit, (login) => sessions.checkSoon(login));
  const change = (login, allow, caller = ADMIN, now = T0) => list.serve("POST", { login, allow }, caller, now);
  return { store, tokens, audit, sessions, gate, desk, list, change, github };
}

/** A console issue as the Worker asks for it after GitHub reported `permission`. */
async function issue(part, permission, { login = "ExampleUser", account = 123, now = T0, refresh } = {}) {
  const minted = await mintToken();
  const githubToken = `gho_${randomBytes(18).toString("hex")}`;
  const key = await sealKey(minted.token);
  const result = part.desk.handle(
    "/login/issue",
    {
      channel: CHANNEL,
      account,
      login,
      ...(refresh === undefined ? { role: "console" } : { refresh: { id: refresh.id, hash: refresh.hash } }),
      permission,
      id: minted.id,
      hash: minted.hash,
      sealed: await seal(githubToken, key, minted.id),
    },
    now,
  );
  const header = JSON.stringify({ kind: "token", id: minted.id, hash: minted.hash, seal: key });
  return { status: result.response.status, body: await result.response.json(), ...minted, header };
}

async function request(part, session, now) {
  await part.sessions.recheck(JSON.parse(session.header), now);
  return part.gate.admit(session.header, "console", now);
}

test("an allow-listed write collaborator gets a console session", async () => {
  const part = setup();
  assert.equal(part.change("ExampleUser", true).response.status, 200);
  const session = await issue(part, "push");
  assert.equal(session.status, 201);
  assert.equal(session.body.role, "console");
  assert.equal((await request(part, session, T0 + CONSOLE_CHECK_MS)).ok, true, "the check keeps an allowed writer");
  assert.equal(part.github.calls, 1);
});

test("a write collaborator that is not on the list is refused", async () => {
  const part = setup();
  part.change("OtherUser", true);
  const refused = await issue(part, "push");
  assert.equal(refused.status, 403);
  assert.equal(refused.body.error.code, "github_access");
  assert.match(refused.body.error.message, /console allow-list/);
  assert.equal(part.tokens.list(T0).length, 0, "no token row for a refused login");
});

test("a non-collaborator or a reader on the list is refused", async () => {
  const part = setup();
  part.change("ExampleUser", true);
  // GitHub reports pull for a reader of a private repository. An outsider gets no permission at all (verifyGitHub refuses).
  for (const permission of ["pull", "none", undefined]) {
    const refused = await issue(part, permission);
    assert.ok(refused.status === 403 || refused.status === 500, `${permission} must be refused`);
  }
  assert.equal(consolePermits(part.store.sql, "pull", "ExampleUser", 123), false);
  assert.equal(consolePermits(part.store.sql, undefined, "ExampleUser", 123), false);
  assert.equal(consolePermits(part.store.sql, "push", "bad/login", 123), false);
  assert.equal(consolePermits(part.store.sql, "push", "ExampleUser", undefined), false);
  assert.equal(part.tokens.list(T0).length, 0);
});

test("admin and maintain keep console access without the list", async () => {
  const part = setup();
  for (const permission of ["admin", "maintain"]) assert.equal((await issue(part, permission)).status, 201);
  part.github.answer = { ok: true, value: { id: 123, login: "ExampleUser", permission: "maintain" } };
  const session = await issue(part, "admin");
  assert.equal((await request(part, session, T0 + CONSOLE_CHECK_MS)).ok, true);
});

test("the list does not depend on the case of the login", async () => {
  const part = setup();
  part.change("exampleuser", true);
  assert.equal((await issue(part, "push")).status, 201);
  assert.equal(part.change("EXAMPLEUSER", true).response.status, 200);
  assert.equal(part.list.list().length, 1, "one row for each login");
});

test("a removed login is suspended at the next check and refused at the next refresh", async () => {
  const part = setup();
  part.change("ExampleUser", true);
  const session = await issue(part, "push");
  const kept = await issue(part, "push");
  assert.equal((await request(part, session, T0 + MINUTE)).ok, true);
  assert.equal(part.github.calls, 0, "no check before 15 minutes");
  assert.equal(part.change("ExampleUser", false, ADMIN, T0 + 2 * MINUTE).response.status, 200);
  // The removal makes the next request check GitHub at once, not 15 minutes later.
  const ended = await request(part, session, T0 + 3 * MINUTE);
  assert.equal(part.github.calls, 1);
  assert.equal(ended.ok, false);
  assert.ok(
    ended.refusal.message.startsWith(
      "session suspended: GitHub permission is push and the login is not on the console allow-list. ",
    ),
  );
  // #303: the check suspends the session; only a revoke command revokes it.
  assert.equal(part.audit.entries({ op: "token_revoke" }, T0 + 3 * MINUTE).length, 0);
  const [entry] = part.audit.entries({ op: "console_suspend" }, T0 + 3 * MINUTE);
  assert.equal(entry.who, CHECK_ACTOR);
  // A refresh of a live session of the removed login is refused too.
  const refreshed = await issue(part, "push", { now: T0 + 3 * MINUTE, refresh: kept });
  assert.equal(refreshed.status, 403);
});

test("each change of the list is audited; a repeat changes nothing and writes no entry", () => {
  const part = setup();
  const added = part.change("ExampleUser", true);
  assert.match(added.auditLine, /^coor: audit /);
  assert.equal(part.change("ExampleUser", true).auditLine, undefined);
  part.change("ExampleUser", false, ADMIN, T0 + MINUTE);
  assert.equal(part.change("ExampleUser", false, ADMIN, T0 + MINUTE).auditLine, undefined);
  const [allow] = part.audit.entries({ op: "console_allow" }, T0 + MINUTE);
  const [deny] = part.audit.entries({ op: "console_deny" }, T0 + MINUTE);
  for (const [entry, what] of [
    [allow, "console_allow"],
    [deny, "console_deny"],
  ]) {
    assert.equal(entry.who, "admin secret");
    assert.equal(entry.what, what);
    assert.equal(entry.target, "console access for github:ExampleUser");
  }
  assert.equal(part.audit.entries({}, T0 + MINUTE).length, 2);
});

test("a channel-admin can read the list but cannot change it; a bad body is refused", async () => {
  const part = setup();
  part.change("ExampleUser", true);
  const read = part.list.serve("GET", null, CHANNEL_ADMIN, T0);
  const listed = await read.response.json();
  assert.deepEqual(listed.logins, [
    { login: "ExampleUser", added_at: new Date(T0).toISOString(), added_by: "admin secret", github_id: null },
  ]);
  assert.equal(part.change("OtherUser", true, CHANNEL_ADMIN).response.status, 403);
  assert.equal(part.change("ExampleUser", false, CHANNEL_ADMIN).response.status, 403);
  for (const body of [
    {},
    { login: "ExampleUser" },
    { login: "ExampleUser", allow: "yes" },
    { login: "-bad", allow: true },
    { login: "a".repeat(40), allow: true },
    { login: "ExampleUser", allow: true, extra: 1 },
    [],
    null,
  ])
    assert.equal(part.list.serve("POST", body, ADMIN, T0).response.status, 400, JSON.stringify(body));
  assert.equal(part.list.serve("DELETE", null, ADMIN, T0).response.status, 405);
  assert.equal(part.list.list().length, 1);
});

test("the list has a limit", () => {
  const part = setup();
  for (let i = 0; i < MAX_CONSOLE_ALLOW; i++) assert.equal(part.change(`user-${i}`, true).response.status, 200);
  assert.equal(part.change("one-more", true).response.status, 409);
  assert.equal(part.change("user-0", true).response.status, 200, "a repeat is not a new row");
});

test("a removed login is suspended also when GitHub does not answer the forced check", async () => {
  const part = setup();
  part.change("ExampleUser", true);
  const session = await issue(part, "push");
  part.change("ExampleUser", false, ADMIN, T0 + MINUTE);
  part.github.answer = { ok: false, refusal: { status: 502, code: "github_unavailable", message: "x" } };
  const ended = await request(part, session, T0 + 2 * MINUTE);
  assert.equal(ended.ok, false);
  assert.ok(
    ended.refusal.message.startsWith(
      "session suspended: the login left the console allow-list and GitHub did not answer. ",
    ),
  );
});

const UNAVAILABLE = { ok: false, refusal: { status: 502, code: "github_unavailable", message: "x" } };
const RATE_LIMITED = {
  ok: false,
  refusal: { status: 503, code: "github_unavailable", message: "GitHub rate limit; try again later" },
};

test("a session that only the list admits is suspended when GitHub does not answer the 15-minute check", async () => {
  for (const answer of [UNAVAILABLE, RATE_LIMITED]) {
    const part = setup();
    part.change("ExampleUser", true);
    const session = await issue(part, "push");
    part.github.answer = answer;
    const ended = await request(part, session, T0 + CONSOLE_CHECK_MS);
    assert.equal(part.github.calls, 1);
    assert.equal(ended.ok, false, answer.refusal.message);
    assert.ok(
      ended.refusal.message.startsWith(
        "session suspended: the console allow-list admits the login and GitHub did not answer the write check. ",
      ),
    );
    const [entry] = part.audit.entries({ op: "console_suspend" }, T0 + CONSOLE_CHECK_MS);
    assert.equal(entry.who, CHECK_ACTOR);
  }
});

test("an admin or maintain session keeps the 24-hour rule when GitHub does not answer", async () => {
  for (const permission of ["admin", "maintain"]) {
    for (const answer of [UNAVAILABLE, RATE_LIMITED]) {
      const part = setup();
      // Also on the list: GitHub reports admin or maintain, so the list does not admit the session.
      part.change("ExampleUser", true);
      const session = await issue(part, permission);
      part.github.answer = answer;
      assert.equal((await request(part, session, T0 + CONSOLE_CHECK_MS)).ok, true, `${permission} is kept`);
      assert.equal(part.github.calls, 1);
    }
  }
});

test("a session whose check reports push becomes list-only; one that reports admin again does not", async () => {
  const part = setup();
  part.change("ExampleUser", true);
  const session = await issue(part, "admin");
  // GitHub now reports push: the list keeps the session, and from now on it fails closed.
  assert.equal((await request(part, session, T0 + CONSOLE_CHECK_MS)).ok, true);
  part.github.answer = UNAVAILABLE;
  assert.equal((await request(part, session, T0 + 2 * CONSOLE_CHECK_MS)).ok, false);

  const back = setup();
  back.change("ExampleUser", true);
  const promoted = await issue(back, "push");
  back.github.answer = { ok: true, value: { id: 123, login: "ExampleUser", permission: "maintain" } };
  assert.equal((await request(back, promoted, T0 + CONSOLE_CHECK_MS)).ok, true);
  back.github.answer = UNAVAILABLE;
  assert.equal((await request(back, promoted, T0 + 2 * CONSOLE_CHECK_MS)).ok, true, "maintain keeps the 24-hour rule");
});

test("a parallel request waits for the forced check after deny and is refused", async () => {
  const part = setup();
  part.change("ExampleUser", true);
  const session = await issue(part, "push");
  part.change("ExampleUser", false, ADMIN, T0 + MINUTE);
  let answer;
  const slow = new Promise((resolve) => (answer = resolve));
  const sessions = new ConsoleSessions(part.store, part.tokens, part.audit, () => {
    part.github.calls++;
    return slow;
  });
  const gate = new Gate(part.tokens, part.audit, undefined, sessions);
  const now = T0 + 2 * MINUTE;
  const run = async () => {
    await sessions.recheck(JSON.parse(session.header), now);
    return gate.admit(session.header, "console", now);
  };
  const first = run();
  const second = run();
  // Let both requests reach their wait; neither is admitted before GitHub answers.
  await new Promise((resolve) => setTimeout(resolve, 10));
  answer(UNAVAILABLE);
  const results = await Promise.all([first, second]);
  assert.equal(part.github.calls, 1, "one check for both requests");
  for (const result of results) assert.equal(result.ok, false);
});

test("a request with a wrong hash cannot start a check that a correct request then shares", async () => {
  const part = setup();
  part.change("ExampleUser", true);
  const session = await issue(part, "push");
  part.change("ExampleUser", false, ADMIN, T0 + MINUTE);
  const now = T0 + 2 * MINUTE;
  const wrong = { ...JSON.parse(session.header), hash: "0".repeat(64) };
  // The same tick: the wrong request is not awaited before the correct one starts.
  const first = part.sessions.recheck(wrong, now);
  const second = part.sessions.recheck(JSON.parse(session.header), now);
  await Promise.all([first, second]);
  assert.equal(part.github.calls, 1, "the correct request makes its own forced check");
  const result = part.gate.admit(session.header, "console", now);
  assert.equal(result.ok, false);
  assert.match(result.refusal.message, /^session suspended: .*console allow-list/);
});

test("the check time stays 0 until a good answer, so a check lost with its object runs again", async () => {
  const part = setup();
  part.change("ExampleUser", true);
  const session = await issue(part, "push");
  part.change("ExampleUser", false, ADMIN, T0 + MINUTE);
  // The channel object stops while GitHub does not answer: this check never ends.
  const lost = new ConsoleSessions(part.store, part.tokens, part.audit, () => new Promise(() => {}));
  void lost.recheck(JSON.parse(session.header), T0 + 2 * MINUTE);
  await new Promise((resolve) => setTimeout(resolve, 10));
  // The new object finds the forced mark and checks at the next request, also within 15 minutes.
  const result = await request(part, session, T0 + 3 * MINUTE);
  assert.equal(part.github.calls, 1, "the next request checks again");
  assert.equal(result.ok, false);
  assert.match(result.refusal.message, /^session suspended: .*console allow-list/);
});

test("the gate refuses a session whose check is due when no recheck ran", async () => {
  const part = setup();
  part.change("ExampleUser", true);
  const session = await issue(part, "push");
  assert.equal(part.gate.admit(session.header, "read", T0 + CONSOLE_CHECK_MS).ok, true, "a one-minute margin");
  const due = part.gate.admit(session.header, "read", T0 + CONSOLE_CHECK_MS + MINUTE);
  assert.equal(due.ok, false, "15 minutes and the margin with no check");
  assert.equal(due.refusal.status, 401);
  part.change("ExampleUser", false, ADMIN, T0 + 2 * MINUTE);
  assert.equal(part.gate.admit(session.header, "read", T0 + 2 * MINUTE).ok, false, "a forced check is due at once");
  assert.equal(part.github.calls, 0, "admit never calls GitHub");
});

test("an exception in a forced check or in the check of a list-only session suspends the session", async () => {
  for (const [permission, deny] of [
    ["admin", true],
    ["push", false],
  ]) {
    const part = setup();
    part.change("ExampleUser", true);
    const session = await issue(part, permission);
    if (deny) part.change("ExampleUser", false, ADMIN, T0 + MINUTE);
    const sessions = new ConsoleSessions(part.store, part.tokens, part.audit, async () => {
      throw new Error("boom");
    });
    const now = T0 + CONSOLE_CHECK_MS;
    await sessions.recheck(JSON.parse(session.header), now);
    const result = part.gate.admit(session.header, "console", now);
    assert.equal(result.ok, false, `${permission} deny=${deny}`);
    assert.ok(result.refusal.message.startsWith("session suspended: the console permission check failed. "));
  }
  // An admin session with no forced check keeps the old rule: an exception only logs.
  const part = setup();
  const session = await issue(part, "admin");
  const sessions = new ConsoleSessions(part.store, part.tokens, part.audit, async () => {
    throw new Error("boom");
  });
  await sessions.recheck(JSON.parse(session.header), T0 + CONSOLE_CHECK_MS);
  assert.equal(part.gate.admit(session.header, "console", T0 + CONSOLE_CHECK_MS).ok, true);
});

test("the first sign-in binds the account id, so a new owner of the login is refused", async () => {
  const part = setup();
  part.change("ExampleUser", true);
  assert.deepEqual(
    part.list.list().map((row) => row.github_id),
    [null],
  );
  assert.equal((await issue(part, "push", { account: 123 })).status, 201);
  assert.deepEqual(
    part.list.list().map((row) => row.github_id),
    [123],
  );
  // The login was renamed and a different account took it; it also has push.
  const taken = await issue(part, "push", { account: 456 });
  assert.equal(taken.status, 403);
  assert.equal(consolePermits(part.store.sql, "push", "ExampleUser", 456), false);
  assert.equal(consolePermits(part.store.sql, "push", "ExampleUser", 123), true);
  // A new allow after deny clears the binding: the admin decides again.
  part.change("ExampleUser", false);
  part.change("ExampleUser", true);
  assert.equal(consolePermits(part.store.sql, "push", "ExampleUser", 456), true);
});
