// Tests of NeoTech/agent-swarm#303 (worker/src/console_sessions.ts, console_suspend.ts): a failed or unavailable GitHub permission check suspends a console session; only a revoke command revokes it.

import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { test } from "node:test";
import { AuditLog } from "../dist/audit.js";
import { mintToken } from "../dist/auth.js";
import { seal, sealKey } from "../dist/console_seal.js";
import { ConsoleAllowList } from "../dist/console_allow.js";
import { CHECK_ACTOR, CONSOLE_CHECK_MS, CONSOLE_UNCHECKED_MS, ConsoleSessions } from "../dist/console_sessions.js";
import { Gate } from "../dist/gate.js";
import { LoginDesk } from "../dist/login_desk.js";
import { TokenTable } from "../dist/token_table.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 11, 2);
const MINUTE = 60_000;
const CHANNEL = "neotech/camcraft";
const ADMIN = { agent: "", role: "admin", token: null, expires: null, limits: null, actor: "admin secret" };
const GOOD = (permission = "admin", id = 123) => ({ ok: true, value: { id, login: "ExampleUser", permission } });
const NO = (code, status = 403) => ({ ok: false, refusal: { status, code, message: "x" } });
const UNAVAILABLE = NO("github_unavailable", 502);

function setup(verify) {
  const store = storage();
  const tokens = new TokenTable(store);
  const audit = new AuditLog(store);
  const github = { calls: 0, answer: GOOD() };
  const fake = async () => {
    github.calls++;
    if (github.answer instanceof Error) throw github.answer;
    return github.answer;
  };
  const sessions = new ConsoleSessions(store, tokens, audit, verify ?? fake);
  const gate = new Gate(tokens, audit, undefined, sessions);
  const desk = new LoginDesk(store.sql, tokens, audit, undefined, sessions);
  assert.equal(desk.configure({ login: "on" }).status, 200);
  const list = new ConsoleAllowList(store, audit, (login) => sessions.checkSoon(login));
  const change = (login, allow, now = T0) => list.serve("POST", { login, allow }, ADMIN, now);
  return { store, tokens, audit, sessions, gate, desk, change, github };
}

/** A console sign-in as the Worker asks for it. `refresh` is the session that the new sign-in replaces. */
async function signIn(part, permission = "admin", { now = T0, refresh } = {}) {
  const minted = await mintToken();
  const key = await sealKey(minted.token);
  const sealed = await seal(`gho_${randomBytes(18).toString("hex")}`, key, minted.id);
  const result = part.desk.handle(
    "/login/issue",
    {
      channel: CHANNEL,
      account: 123,
      login: "ExampleUser",
      ...(refresh === undefined ? { role: "console" } : { refresh: { id: refresh.id, hash: refresh.hash } }),
      permission,
      id: minted.id,
      hash: minted.hash,
      sealed,
    },
    now,
  );
  assert.equal(result.response.status, 201);
  return { ...minted, header: JSON.stringify({ kind: "token", id: minted.id, hash: minted.hash, seal: key }) };
}

async function request(part, session, now) {
  await part.sessions.recheck(JSON.parse(session.header), now);
  return part.gate.admit(session.header, "console", now);
}

/** The session is refused as suspended for `why`, it is not revoked, and the audit history says so. */
function assertSuspended(part, session, result, why, now) {
  assert.equal(result.ok, false, `suspended: ${why}`);
  assert.equal(result.refusal.status, 403);
  assert.equal(result.refusal.code, "session_suspended");
  assert.ok(result.refusal.message.startsWith(`session suspended: ${why}. `), result.refusal.message);
  const row = part.tokens.list(now).find((t) => t.token_id === session.id);
  assert.equal(row.state, "live", "the token is not revoked");
  assert.equal(part.audit.entries({ op: "token_revoke" }, now).length, 0, "no token_revoke entry");
  const [entry] = part.audit.entries({ op: "console_suspend" }, now);
  assert.equal(entry.who, CHECK_ACTOR);
  assert.equal(entry.why, why);
  assert.deepEqual(entry.token_ids, [session.id]);
}

/** A later good check resumes the session with no new sign-in and writes a console_resume entry. */
async function assertResumes(part, session, now) {
  part.github.answer = GOOD();
  const result = await request(part, session, now);
  assert.equal(result.ok, true, "a good check resumes the session");
  const [entry] = part.audit.entries({ op: "console_resume" }, now);
  assert.equal(entry.who, CHECK_ACTOR);
  assert.deepEqual(entry.token_ids, [session.id]);
}

test("an unreadable sealed sign-in suspends the session", async () => {
  const part = setup();
  const session = await signIn(part);
  part.store.sql.exec("UPDATE console_session_state SET sealed = 'v1.broken' WHERE token_id = ?", session.id);
  const now = T0 + CONSOLE_CHECK_MS;
  assertSuspended(part, session, await request(part, session, now), "the broker cannot read the GitHub sign-in", now);
  assert.match((await request(part, session, now + 2 * MINUTE)).refusal.message, /coor login --console/);
});

test("a GitHub refusal suspends the session and a good check resumes it", async () => {
  for (const [code, why] of [
    ["github_access", "GitHub reports no access to the repository"],
    ["github_token", "GitHub no longer accepts the sign-in"],
    ["login_disabled", "GitHub sign-in is not enabled on the broker"],
  ]) {
    const part = setup();
    const session = await signIn(part);
    part.github.answer = NO(code);
    const now = T0 + CONSOLE_CHECK_MS;
    assertSuspended(part, session, await request(part, session, now), why, now);
    await assertResumes(part, session, now + MINUTE);
  }
});

test("a different account suspends the session", async () => {
  const part = setup();
  const session = await signIn(part);
  part.github.answer = GOOD("admin", 999);
  const now = T0 + CONSOLE_CHECK_MS;
  assertSuspended(part, session, await request(part, session, now), "GitHub reports a different account", now);
  await assertResumes(part, session, now + MINUTE);
});

test("a lost permission suspends the session and a restored one resumes it", async () => {
  const part = setup();
  const session = await signIn(part);
  part.github.answer = GOOD("push");
  const now = T0 + CONSOLE_CHECK_MS;
  const why = "GitHub permission is push and the login is not on the console allow-list";
  assertSuspended(part, session, await request(part, session, now), why, now);
  await assertResumes(part, session, now + MINUTE);
});

test("no GitHub answer for an allow-list session suspends it", async () => {
  const part = setup();
  part.change("ExampleUser", true);
  const session = await signIn(part, "push");
  part.github.answer = UNAVAILABLE;
  const now = T0 + CONSOLE_CHECK_MS;
  const why = "the console allow-list admits the login and GitHub did not answer the write check";
  assertSuspended(part, session, await request(part, session, now), why, now);
  await assertResumes(part, session, now + MINUTE);
});

test("no GitHub answer for the forced check after deny suspends the session", async () => {
  const part = setup();
  part.change("ExampleUser", true);
  const session = await signIn(part, "admin");
  part.change("ExampleUser", false, T0 + MINUTE);
  part.github.answer = UNAVAILABLE;
  const now = T0 + 2 * MINUTE;
  const why = "the login left the console allow-list and GitHub did not answer";
  assertSuspended(part, session, await request(part, session, now), why, now);
  // GitHub is still down a minute later: the session stays suspended, it does not resume by itself.
  assert.equal((await request(part, session, now + MINUTE)).ok, false);
  await assertResumes(part, session, now + 2 * MINUTE);
});

test("no good check for 24 hours suspends the session", async () => {
  const part = setup();
  const session = await signIn(part);
  part.github.answer = UNAVAILABLE;
  let now = T0;
  while (now + CONSOLE_CHECK_MS < T0 + CONSOLE_UNCHECKED_MS) {
    now += CONSOLE_CHECK_MS;
    assert.equal((await request(part, session, now)).ok, true, "live during the first 24 hours");
  }
  now = T0 + CONSOLE_UNCHECKED_MS;
  assertSuspended(part, session, await request(part, session, now), "no good permission check for 24 h", now);
  await assertResumes(part, session, now + MINUTE);
});

test("an exception in a fail-closed check suspends the session", async () => {
  for (const [permission, deny] of [
    ["admin", true],
    ["push", false],
  ]) {
    const part = setup();
    part.change("ExampleUser", true);
    const session = await signIn(part, permission);
    if (deny) part.change("ExampleUser", false, T0 + MINUTE);
    part.github.answer = new Error("boom");
    const now = T0 + CONSOLE_CHECK_MS;
    assertSuspended(part, session, await request(part, session, now), "the console permission check failed", now);
    if (deny) part.change("ExampleUser", true, now);
    await assertResumes(part, session, now + MINUTE);
  }
});

test("a suspended session checks again at most once each minute and refuses each request meanwhile", async () => {
  const part = setup();
  const session = await signIn(part);
  part.github.answer = NO("github_access");
  const now = T0 + CONSOLE_CHECK_MS;
  await request(part, session, now);
  assert.equal(part.github.calls, 1);
  part.github.answer = GOOD();
  const early = await request(part, session, now + 30_000);
  assert.equal(early.ok, false, "no request is served before a good check");
  assert.equal(part.github.calls, 1, "no check within the minute");
  assert.equal(part.gate.admit(session.header, "read", now + 2 * MINUTE).ok, false, "a route with no recheck");
  assert.equal((await request(part, session, now + MINUTE)).ok, true);
  assert.equal(part.github.calls, 2);
});

test("one suspension writes one audit entry; a repeat of the same reason writes none", async () => {
  const part = setup();
  const session = await signIn(part);
  part.github.answer = NO("github_access");
  for (let i = 0; i < 4; i++) await request(part, session, T0 + CONSOLE_CHECK_MS + i * MINUTE);
  assert.equal(part.audit.entries({ op: "console_suspend" }, T0 + DAY).length, 1);
});

const DAY = 24 * 60 * MINUTE;

test("no GitHub answer does not replace the reason of a suspension, so a flapping GitHub writes no entries", async () => {
  const part = setup();
  part.change("ExampleUser", true);
  const session = await signIn(part, "push");
  const now = T0 + CONSOLE_CHECK_MS;
  part.change("ExampleUser", false, now - MINUTE);
  part.github.answer = GOOD("push");
  await request(part, session, now);
  for (let i = 1; i <= 6; i++) {
    part.github.answer = i % 2 === 1 ? UNAVAILABLE : GOOD("push");
    const result = await request(part, session, now + i * MINUTE);
    assert.match(result.refusal.message, /^session suspended: GitHub permission is push and the login is not on/);
  }
  assert.equal(part.github.calls, 7, "one check each minute, also with no answer");
  assert.equal(part.audit.entries({ op: "console_suspend" }, now + DAY).length, 1);
});

test("a revoked session does not show as suspended in the token list", async () => {
  const part = setup();
  const session = await signIn(part);
  part.github.answer = NO("github_access");
  await request(part, session, T0 + CONSOLE_CHECK_MS);
  part.tokens.revoke({ token_id: session.id }, "admin secret", T0 + CONSOLE_CHECK_MS + MINUTE);
  const [row] = (await part.gate.desk("/tokens/list", null, {}, T0 + DAY).response.json()).tokens;
  assert.equal(row.state, "revoked");
  assert.equal(row.console.suspended, undefined);
});

test("a revoke command still revokes a suspended session", async () => {
  const part = setup();
  const session = await signIn(part);
  part.github.answer = NO("github_access");
  await request(part, session, T0 + CONSOLE_CHECK_MS);
  const revoked = part.gate.desk(
    "/tokens/revoke",
    { channel: CHANNEL, target: { token_id: session.id, reason: "laptop lost" } },
    { actor: "admin secret", role: "admin" },
    T0 + CONSOLE_CHECK_MS + MINUTE,
  );
  assert.deepEqual((await revoked.response.json()).revoked, [session.id]);
  part.github.answer = GOOD();
  const ended = await request(part, session, T0 + CONSOLE_CHECK_MS + 3 * MINUTE);
  assert.equal(ended.refusal.message, "session ended: revoked by admin secret: laptop lost");
});

test("a suspended session can revoke itself and can use no other route", async () => {
  const part = setup();
  const session = await signIn(part);
  part.github.answer = NO("github_access");
  await request(part, session, T0 + CONSOLE_CHECK_MS);
  // Later than the check limit: the own revoke needs no recent GitHub check.
  const now = T0 + 2 * CONSOLE_CHECK_MS + 2 * MINUTE;
  for (const action of ["console", "read", "send", "identify", "presence", "audit", "metrics", "list_leases"])
    assert.equal(part.gate.admit(session.header, action, now).refusal.code, "session_suspended", action);
  // The own-revoke mark opens the "identify" action only.
  assert.equal(part.gate.admit(session.header, "send", now, true).refusal.code, "session_suspended");
  const admitted = part.gate.admit(session.header, "identify", now, true);
  assert.equal(admitted.ok, true, "the holder can revoke the suspended session");
  const revoked = part.gate.revokeOwn({ channel: CHANNEL }, admitted.value, now);
  assert.deepEqual((await revoked.response.json()).revoked, [session.id]);
  assert.equal(part.gate.admit(session.header, "identify", now, true).refusal.status, 401);
});

/** Start the due check of a session, revoke its token while GitHub answers, then give `answer`. */
async function revokeDuringCheck(held, answer, permission = "admin") {
  let reply = () => Promise.resolve(NO("github_access"));
  const part = setup(() => reply());
  part.change("ExampleUser", true);
  const session = await signIn(part, permission);
  let now = T0 + CONSOLE_CHECK_MS;
  if (held) {
    await request(part, session, now);
    now += MINUTE;
  }
  const asked = Promise.withResolvers();
  const github = Promise.withResolvers();
  reply = () => {
    asked.resolve();
    return github.promise;
  };
  const check = part.sessions.recheck(JSON.parse(session.header), now);
  await asked.promise;
  part.tokens.revoke({ token_id: session.id }, "admin secret", now);
  if (answer instanceof Error) github.reject(answer);
  else github.resolve(answer);
  await check;
  return {
    suspends: part.audit.entries({ op: "console_suspend" }, now).length,
    resumes: part.audit.entries({ op: "console_resume" }, now).length,
  };
}

test("a revoke during the GitHub check leaves no suspend entry after it", async () => {
  assert.deepEqual(await revokeDuringCheck(false, NO("github_access")), { suspends: 0, resumes: 0 });
  // The error path of a fail-closed check (an allow-list session) also checks the token again.
  assert.deepEqual(await revokeDuringCheck(true, new Error("boom"), "push"), { suspends: 1, resumes: 0 });
});

test("a revoke during the GitHub check leaves no resume entry after it", async () => {
  // The one suspend entry is from before the revoke.
  assert.deepEqual(await revokeDuringCheck(true, GOOD()), { suspends: 1, resumes: 0 });
});

test("the token list shows a suspended session with its reason", async () => {
  const part = setup();
  const session = await signIn(part);
  part.github.answer = NO("github_access");
  const now = T0 + CONSOLE_CHECK_MS;
  await request(part, session, now);
  const [row] = (await part.gate.desk("/tokens/list", null, {}, now).response.json()).tokens;
  assert.equal(row.state, "live");
  assert.deepEqual(row.console.suspended, {
    reason: "GitHub reports no access to the repository",
    since: new Date(now).toISOString(),
  });
});

test("a new sign-in of the same person replaces the old session and the audit history says why", async () => {
  const part = setup();
  const old = await signIn(part);
  part.github.answer = NO("github_access");
  await request(part, old, T0 + CONSOLE_CHECK_MS);
  const now = T0 + CONSOLE_CHECK_MS + MINUTE;
  const fresh = await signIn(part, "admin", { now, refresh: old });
  assert.equal((await request(part, fresh, now)).ok, true);
  const ended = await request(part, old, now);
  assert.match(ended.refusal.message, /^session ended: .*replaced by a new sign-in/);
  const [entry] = part.audit.entries({ op: "token_revoke" }, now);
  assert.equal(entry.who, "github:ExampleUser");
  assert.equal(entry.why, "replaced by a new sign-in of the same account");
});
