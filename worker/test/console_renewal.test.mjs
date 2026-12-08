// Unit tests of the renewal of the GitHub sign-in of a console session (NeoTech/agent-swarm#381; GitHub OAuth refresh tokens) on node:sqlite with a test clock and a fake GitHub.

import assert from "node:assert/strict";
import { test } from "node:test";
import { CONSOLE_CHECK_MS, CONSOLE_UNCHECKED_MS } from "../dist/console_sessions.js";
import { HOUR, MINUTE, T0, assertNoSecret, login, renewalSetup, request } from "./support/renewal.mjs";

test("a console in use is renewed before the access token expires and stays signed in", async () => {
  const part = renewalSetup();
  const session = await login(part);
  // 8 hours of use with one request each 15 minutes, then more than one more life of an access token.
  for (let now = T0; now <= T0 + 20 * HOUR; now += CONSOLE_CHECK_MS) {
    part.github.now = now;
    assert.equal((await request(part, session, now)).ok, true, `live after ${(now - T0) / HOUR} h`);
  }
  assert.equal(part.github.renewals, 2);
  assert.equal(part.audit.entries({ op: "console_renew" }, T0 + 20 * HOUR).length, 2);
  assert.equal(part.audit.entries({ op: "console_suspend" }, T0 + 20 * HOUR).length, 0);
  assert.equal(part.audit.entries({ op: "token_revoke" }, T0 + 20 * HOUR).length, 0);
  assert.deepEqual(await session.stored(), part.github.pair);
  assertNoSecret(part, session);
});

test("a console that was idle for more than 8 hours renews after the refused access token", async () => {
  const part = renewalSetup();
  const session = await login(part);
  part.github.now = T0 + 24 * HOUR;
  assert.equal((await request(part, session, T0 + 24 * HOUR)).ok, true);
  assert.equal(part.github.renewals, 1);
  assert.equal(part.audit.entries({ op: "console_suspend" }, T0 + 24 * HOUR).length, 0);
  assertNoSecret(part, session);
});

test("a refused refresh token suspends one time, says why and is not tried again", async () => {
  const part = renewalSetup();
  const session = await login(part);
  part.github.mode = "refused";
  const start = T0 + 9 * HOUR;
  part.github.now = start;
  const refused = await request(part, session, start);
  assert.equal(refused.refusal.code, "session_suspended");
  assert.match(refused.refusal.message, /^session suspended: GitHub refused the renewal of the sign-in/);
  for (let i = 1; i <= 5; i++) assert.equal((await request(part, session, start + i * MINUTE)).ok, false);
  assert.equal(part.github.renewals, 1, "a refused refresh token is not sent again");
  assert.equal(part.audit.entries({ op: "console_suspend" }, start + HOUR).length, 1);
  assert.match(part.sessions.held(session.id).reason, /^GitHub refused the renewal/);
  assert.equal(part.tokens.list(start)[0].state, "live", "the coor token is not revoked");
  assertNoSecret(part, session);
});

test("a refusal before the expiry keeps the session until the access token ends, with no flapping", async () => {
  const part = renewalSetup();
  const session = await login(part);
  part.github.mode = "refused";
  for (let now = T0 + 7 * HOUR + 15 * MINUTE; now < T0 + 8 * HOUR; now += CONSOLE_CHECK_MS) {
    part.github.now = now;
    assert.equal((await request(part, session, now)).ok, true);
  }
  part.github.now = T0 + 8 * HOUR + MINUTE;
  assert.equal((await request(part, session, part.github.now)).ok, false);
  assert.match(part.sessions.held(session.id).reason, /^GitHub refused the renewal/);
  assert.equal(part.github.renewals, 1);
  assert.equal(part.audit.entries({ op: "console_suspend" }, part.github.now).length, 1);
  assert.equal(part.audit.entries({ op: "console_resume" }, part.github.now).length, 0);
});

test("a transient GitHub error keeps the pair, and a later check renews", async () => {
  for (const mode of ["unavailable", "config"]) {
    const part = renewalSetup();
    const session = await login(part);
    const before = await session.stored();
    part.github.mode = mode;
    part.github.now = T0 + 7 * HOUR + 15 * MINUTE;
    assert.equal((await request(part, session, part.github.now)).ok, true, "the access token is still good");
    assert.deepEqual(await session.stored(), before);
    assert.equal(part.audit.entries({ op: "console_suspend" }, part.github.now).length, 0);
    part.github.mode = "ok";
    part.github.now += CONSOLE_CHECK_MS;
    assert.equal((await request(part, session, part.github.now)).ok, true);
    assert.equal(part.github.renewals, 2);
    assert.deepEqual(await session.stored(), part.github.pair);
  }
});

test("an expired access token with no GitHub answer fails closed after 24 hours and resumes later", async () => {
  const part = renewalSetup();
  const session = await login(part);
  part.github.mode = "unavailable";
  part.github.now = T0 + 9 * HOUR;
  assert.equal((await request(part, session, part.github.now)).ok, true);
  part.github.now = T0 + CONSOLE_UNCHECKED_MS;
  const closed = await request(part, session, part.github.now);
  assert.match(closed.refusal.message, /no good permission check for 24 h/);
  part.github.mode = "ok";
  part.github.now += MINUTE;
  assert.equal((await request(part, session, part.github.now)).ok, true);
});

test("a broker that cannot renew says so when the access token ends and keeps the pair", async () => {
  const part = renewalSetup();
  const session = await login(part);
  const before = await session.stored();
  part.github.mode = "config";
  part.github.now = T0 + 9 * HOUR;
  const held = await request(part, session, part.github.now);
  assert.match(held.refusal.message, /the broker cannot renew GitHub sign-ins/);
  assert.deepEqual(await session.stored(), before);
});

test("two parallel requests during a due renewal make one renew call", async () => {
  const part = renewalSetup();
  const session = await login(part);
  part.github.now = T0 + 9 * HOUR;
  const both = await Promise.all([request(part, session, part.github.now), request(part, session, part.github.now)]);
  assert.deepEqual(
    both.map((r) => r.ok),
    [true, true],
  );
  assert.equal(part.github.renewals, 1);
});

test("a renew request during a running check runs after it and uses the saved pair", async () => {
  const part = renewalSetup();
  const session = await login(part);
  part.github.now = T0 + 9 * HOUR;
  const [, outcome] = await Promise.all([
    part.sessions.recheck(session.credential, part.github.now),
    part.sessions.renewNow(session.credential, part.github.now),
  ]);
  assert.equal(outcome, "renewed");
  assert.equal(part.github.renewals, 2, "the second call sends the new refresh token, which GitHub accepts");
  assert.deepEqual(await session.stored(), part.github.pair);
});

test("a revoke during the renew call saves nothing", async () => {
  const part = renewalSetup();
  const session = await login(part);
  const before = await session.stored();
  part.github.during = () => part.tokens.revoke({ token_id: session.id }, "admin secret", part.github.now);
  part.github.now = T0 + 9 * HOUR;
  assert.equal((await request(part, session, part.github.now)).ok, false);
  assert.deepEqual(await session.stored(), before);
  assert.equal(part.audit.entries({ op: "console_renew" }, part.github.now).length, 0);
  assert.equal(part.audit.entries({ op: "console_resume" }, part.github.now).length, 0);
});

test("a stored seal that changed during the renew call is not overwritten", async () => {
  const part = renewalSetup();
  const session = await login(part);
  part.github.during = () =>
    part.store.sql.exec("UPDATE console_session_state SET sealed = 'v1.other' WHERE token_id = ?", session.id);
  part.github.now = T0 + 9 * HOUR;
  await request(part, session, part.github.now);
  const [row] = part.store.sql.exec("SELECT sealed FROM console_session_state").toArray();
  assert.equal(row.sealed, "v1.other");
  assert.equal(part.audit.entries({ op: "console_renew" }, part.github.now).length, 0);
});

test("a seal with a bare access token (before #381) is never renewed", async () => {
  const part = renewalSetup();
  const session = await login(part, { refresh: false });
  part.github.now = T0 + 9 * HOUR;
  const held = await request(part, session, part.github.now);
  assert.match(held.refusal.message, /^session suspended: GitHub no longer accepts the sign-in/);
  assert.equal(part.github.renewals, 0);
});
