// Unit tests of the console session life of NeoTech/agent-swarm#154 (worker/src/console_sessions.ts, console_seal.ts) on node:sqlite with a test clock and a fake GitHub check.

import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { test } from "node:test";
import { AuditLog } from "../dist/audit.js";
import { mintToken } from "../dist/auth.js";
import { seal, sealKey, unseal } from "../dist/console_seal.js";
import {
  CHECK_ACTOR,
  CONSOLE_CHECK_MS,
  CONSOLE_IDLE_MS,
  CONSOLE_UNCHECKED_MS,
  ConsoleSessions,
  githubVerifier,
} from "../dist/console_sessions.js";
import { verifyGitHub } from "../dist/github_login.js";
import { Gate } from "../dist/gate.js";
import { TokenTable } from "../dist/token_table.js";
import { DAY_MS, defaultLimits } from "../dist/token_rules.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 11, 1);
const MINUTE = 60_000;
const CHANNEL = "neotech/camcraft";

/** A broker part with a fake GitHub. `github.answer` is the next answer of the check. */
function setup() {
  const store = storage();
  const tokens = new TokenTable(store);
  const audit = new AuditLog(store);
  const github = { calls: [], answer: { ok: true, value: { id: 123, login: "ExampleUser", permission: "admin" } } };
  const verify = async (token, channel) => {
    github.calls.push({ token, channel });
    return github.answer;
  };
  const sessions = new ConsoleSessions(store, tokens, audit, verify);
  const gate = new Gate(tokens, audit, undefined, sessions);
  return { store, tokens, audit, sessions, gate, github };
}

/** A console session as login_desk.ts makes it. `lasting: false` makes a session from before #154. */
async function login(part, now = T0, lasting = true) {
  const minted = await mintToken();
  const githubToken = `gho_${randomBytes(18).toString("hex")}`;
  const ttl_days = lasting ? 30 : 15 / 1440;
  const issued = part.tokens.issue(
    minted.id,
    minted.hash,
    { agent: "gh-123.console", role: "console", limits: defaultLimits("console"), ttl_days },
    "github:ExampleUser",
    now,
  );
  assert.equal(issued.ok, true);
  part.store.sql.exec("INSERT INTO console_sessions VALUES (?, ?, ?)", minted.id, 123, "ExampleUser");
  const key = await sealKey(minted.token);
  if (lasting) part.sessions.start(minted.id, CHANNEL, await seal(githubToken, key, minted.id), now, false);
  const header = JSON.stringify({ kind: "token", id: minted.id, hash: minted.hash, seal: key });
  return { ...minted, githubToken, header, credential: JSON.parse(header) };
}

/** One console request at `now`: the recheck, then the admission, as channel_object.ts does it. */
async function request(part, session, now) {
  await part.sessions.recheck(session.credential, now);
  return part.gate.admit(session.header, "console", now);
}

test("a console session has no fixed 15-minute expiry", async () => {
  const part = setup();
  const session = await login(part);
  for (const minutes of [14, 16, 60, 24 * 60]) {
    const admitted = await request(part, session, T0 + minutes * MINUTE);
    assert.equal(admitted.ok, true, `the session is live after ${minutes} minutes`);
  }
});

test("a session in use stays live for days and ends after 30 days with no request", async () => {
  const part = setup();
  const session = await login(part);
  // One request each 20 days: each request moves the idle limit.
  for (const day of [20, 40, 60]) assert.equal((await request(part, session, T0 + day * DAY_MS)).ok, true);
  const idle = await request(part, session, T0 + 60 * DAY_MS + CONSOLE_IDLE_MS + 1);
  assert.equal(idle.ok, false);
  assert.equal(idle.refusal.status, 401);
  assert.equal(idle.refusal.message, "session ended: no request for 30 days");
  const listed = part.gate.desk("/tokens/list", null, { actor: "admin secret" }, T0 + 61 * DAY_MS);
  const [row] = (await listed.response.json()).tokens;
  assert.equal(row.console.login, "ExampleUser");
  assert.equal(row.console.idle_limit_days, 30);
  assert.equal(row.console.last_used_at, new Date(T0 + 60 * DAY_MS).toISOString());
  assert.equal(row.console.created_at, new Date(T0).toISOString());
});

test("the broker checks the GitHub permission again after 15 minutes and a loss suspends the session", async () => {
  const part = setup();
  const session = await login(part);
  assert.equal((await request(part, session, T0 + 10 * MINUTE)).ok, true);
  assert.equal(part.github.calls.length, 0, "no check before 15 minutes");
  assert.equal((await request(part, session, T0 + CONSOLE_CHECK_MS)).ok, true);
  assert.deepEqual(part.github.calls, [{ token: session.githubToken, channel: CHANNEL }]);
  assert.equal((await request(part, session, T0 + CONSOLE_CHECK_MS + MINUTE)).ok, true);
  assert.equal(part.github.calls.length, 1, "one check in each 15 minutes");
  part.github.answer = { ok: true, value: { id: 123, login: "ExampleUser", permission: "push" } };
  const lost = await request(part, session, T0 + 2 * CONSOLE_CHECK_MS);
  assert.equal(lost.ok, false);
  assert.ok(
    lost.refusal.message.startsWith(
      "session suspended: GitHub permission is push and the login is not on the console allow-list. ",
    ),
  );
  // #303: the check suspends the session; it does not revoke it.
  const [row] = part.tokens.list(T0 + 2 * CONSOLE_CHECK_MS);
  assert.equal(row.state, "live");
  const entry = part.audit.entries({ op: "console_suspend" }, T0 + 2 * CONSOLE_CHECK_MS)[0];
  assert.equal(entry.who, CHECK_ACTOR);
  assert.equal(entry.why, "GitHub permission is push and the login is not on the console allow-list");
});

test("a lost repository access or a withdrawn GitHub grant suspends the session", async () => {
  for (const [code, why] of [
    ["github_access", "GitHub reports no access to the repository"],
    ["github_token", "GitHub no longer accepts the sign-in"],
  ]) {
    const part = setup();
    const session = await login(part);
    part.github.answer = { ok: false, refusal: { status: 403, code, message: "x" } };
    const ended = await request(part, session, T0 + CONSOLE_CHECK_MS);
    assert.ok(ended.refusal.message.startsWith(`session suspended: ${why}. `), ended.refusal.message);
  }
});

test("a GitHub outage keeps the session and the next check is 15 minutes later", async () => {
  const part = setup();
  const session = await login(part);
  part.github.answer = { ok: false, refusal: { status: 502, code: "github_unavailable", message: "x" } };
  assert.equal((await request(part, session, T0 + CONSOLE_CHECK_MS)).ok, true);
  assert.equal((await request(part, session, T0 + CONSOLE_CHECK_MS + 5 * MINUTE)).ok, true);
  assert.equal(part.github.calls.length, 1);
  part.github.answer = { ok: true, value: { id: 123, login: "ExampleUser", permission: "maintain" } };
  assert.equal((await request(part, session, T0 + 2 * CONSOLE_CHECK_MS)).ok, true);
  assert.equal(part.github.calls.length, 2);
});

test("a revoke by an admin ends the session at its next request and says who and why", async () => {
  const part = setup();
  const session = await login(part);
  const other = await login(part);
  const revoked = part.gate.desk(
    "/tokens/revoke",
    { channel: CHANNEL, target: { console_login: "exampleuser", reason: "laptop lost" } },
    { actor: "admin secret", role: "admin" },
    T0 + MINUTE,
  );
  assert.deepEqual((await revoked.response.json()).revoked.sort(), [session.id, other.id].sort());
  const ended = await request(part, session, T0 + 2 * MINUTE);
  assert.equal(ended.refusal.message, "session ended: revoked by admin secret: laptop lost");
  assert.equal(part.github.calls.length, 0, "a revoked session starts no GitHub check");
});

test("a console login target never revokes an agent token", async () => {
  const part = setup();
  const agent = await mintToken();
  part.tokens.issue(
    agent.id,
    agent.hash,
    { agent: "worker-one", role: "worker", limits: defaultLimits("worker"), ttl_days: 30 },
    "admin secret",
    T0,
  );
  const answer = part.gate.desk(
    "/tokens/revoke",
    { channel: CHANNEL, target: { console_login: "nobody" } },
    { actor: "admin secret", role: "admin" },
    T0,
  );
  assert.deepEqual((await answer.response.json()).revoked, []);
  assert.equal(part.tokens.check(agent.id, agent.hash, T0).ok, true);
  assert.equal(part.tokens.revoke({ console_login: "nobody" }, "test", T0).length, 0);
});

test("a session from before #154 keeps its 15 minutes through the upgrade", async () => {
  const part = setup();
  const session = await login(part, T0, false);
  assert.equal((await request(part, session, T0 + 14 * MINUTE)).ok, true);
  assert.equal(part.github.calls.length, 0, "an old session has no sealed grant to check");
  const ended = await request(part, session, T0 + 15 * MINUTE);
  assert.equal(ended.refusal.message, "session ended: the 15-minute session expired");
  const [row] = (await part.gate.desk("/tokens/list", null, {}, T0).response.json()).tokens;
  assert.equal(row.console.idle_limit_days, undefined);
});

test("an agent token keeps the old refusal text", async () => {
  const part = setup();
  const agent = await mintToken();
  part.tokens.issue(
    agent.id,
    agent.hash,
    { agent: "worker-one", role: "worker", limits: defaultLimits("worker"), ttl_days: 1 },
    "admin secret",
    T0,
  );
  const header = JSON.stringify({ kind: "token", id: agent.id, hash: agent.hash });
  assert.equal(part.gate.admit(header, "read", T0 + 2 * DAY_MS).refusal.message, "the token is expired");
});

test("the stored seal holds no token and opens only with the console token of its session", async () => {
  const part = setup();
  const session = await login(part);
  const text = JSON.stringify(part.store.sql.exec("SELECT * FROM console_session_state").toArray());
  assert.ok(!text.includes(session.githubToken), "no GitHub token at rest");
  assert.ok(!text.includes(session.token) && !text.includes(session.credential.seal), "no console token or key");
  const sealed = part.store.sql.exec("SELECT sealed FROM console_session_state").toArray()[0].sealed;
  assert.equal(await unseal(sealed, session.credential.seal, session.id), session.githubToken);
  assert.equal(await unseal(sealed, await sealKey(`${session.token}x`), session.id), null);
  assert.equal(await unseal(sealed, session.credential.seal, "0123456789abcdef"), null);
  assert.equal(await unseal("v1.bad", session.credential.seal, session.id), null);
});

test("a wrong token hash starts no GitHub check and cannot move the check time", async () => {
  const part = setup();
  const session = await login(part);
  const forged = { ...session.credential, hash: "0".repeat(64) };
  await part.sessions.recheck(forged, T0 + CONSOLE_CHECK_MS);
  assert.equal(part.github.calls.length, 0);
  assert.equal((await request(part, session, T0 + CONSOLE_CHECK_MS)).ok, true);
  assert.equal(part.github.calls.length, 1);
});

test("no log line, audit entry or refusal has a token", async () => {
  const part = setup();
  const session = await login(part);
  const lines = [];
  const original = { log: console.log, warn: console.warn, error: console.error };
  for (const name of ["log", "warn", "error"]) console[name] = (...args) => lines.push(args.join(" "));
  try {
    part.github.answer = { ok: false, refusal: { status: 502, code: "github_unavailable", message: "x" } };
    await request(part, session, T0 + CONSOLE_CHECK_MS);
    part.github.answer = { ok: false, refusal: { status: 401, code: "github_token", message: "x" } };
    const ended = await request(part, session, T0 + 2 * CONSOLE_CHECK_MS);
    lines.push(JSON.stringify(ended), JSON.stringify(part.audit.entries({}, T0 + DAY_MS)));
    lines.push(JSON.stringify(part.tokens.list(T0 + DAY_MS)));
  } finally {
    Object.assign(console, original);
  }
  const text = lines.join("\n");
  assert.ok(lines.length >= 3);
  for (const secret of [session.token, session.githubToken, session.credential.seal, session.hash])
    assert.ok(!text.includes(secret), "no secret in output");
});

test("a session with no successful permission check for 24 hours is suspended (fail closed)", async () => {
  const part = setup();
  const session = await login(part);
  part.github.answer = { ok: false, refusal: { status: 502, code: "github_unavailable", message: "x" } };
  let now = T0;
  while (now + CONSOLE_CHECK_MS < T0 + CONSOLE_UNCHECKED_MS) {
    now += CONSOLE_CHECK_MS;
    assert.equal((await request(part, session, now)).ok, true, `live during the outage at ${now - T0} ms`);
  }
  const ended = await request(part, session, T0 + CONSOLE_UNCHECKED_MS);
  assert.ok(ended.refusal.message.startsWith("session suspended: no good permission check for 24 h. "));
  // A successful check resets the 24 hours.
  const other = setup();
  const kept = await login(other);
  await request(other, kept, T0 + 12 * 60 * MINUTE);
  other.github.answer = { ok: false, refusal: { status: 502, code: "github_unavailable", message: "x" } };
  assert.equal((await request(other, kept, T0 + CONSOLE_UNCHECKED_MS)).ok, true);
});

test("a broker with no GitHub app config suspends the session at its next check", async () => {
  const part = setup();
  const verify = githubVerifier({});
  part.sessions = new ConsoleSessions(part.store, part.tokens, part.audit, verify);
  part.gate = new Gate(part.tokens, part.audit, undefined, part.sessions);
  const session = await login(part);
  assert.equal((await request(part, session, T0 + 10 * MINUTE)).ok, true);
  const ended = await request(part, session, T0 + CONSOLE_CHECK_MS);
  assert.ok(ended.refusal.message.startsWith("session suspended: GitHub sign-in is not enabled on the broker. "));
});

test("a GitHub rate limit is no answer, not a loss of access", async () => {
  const original = globalThis.fetch;
  const repo =
    (status, headers = {}) =>
    async (url) =>
      String(url).includes("/applications/")
        ? Response.json({ user: { login: "ExampleUser", id: 123 } })
        : new Response("{}", { status, headers });
  try {
    for (const [status, headers] of [
      [429, {}],
      [403, { "x-ratelimit-remaining": "0" }],
      [403, { "retry-after": "60" }],
    ]) {
      globalThis.fetch = repo(status, headers);
      const answer = await verifyGitHub("client", "secret", "gho_x", CHANNEL);
      assert.equal(answer.refusal.code, "github_unavailable", `${status} ${JSON.stringify(headers)}`);
    }
    globalThis.fetch = repo(403, { "x-ratelimit-remaining": "4999" });
    assert.equal((await verifyGitHub("client", "secret", "gho_x", CHANNEL)).refusal.code, "github_access");
  } finally {
    globalThis.fetch = original;
  }
});
