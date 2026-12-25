// The kill switch and GitHub sign-in (worker/src/kill_switch.ts, NeoTech/agent-swarm#642) in Miniflare with a mock GitHub REST API, and the first start after an older broker on local SQLite.

import assert from "node:assert/strict";
import { test } from "node:test";

import { AuditLog } from "../dist/audit.js";
import { AccessRequests } from "../dist/access_requests.js";
import { ensureLoginPolicy, finishOldKillSwitch } from "../dist/kill_switch.js";
import { TokenTable } from "../dist/token_table.js";
import { defaultLimits } from "../dist/token_rules.js";
import { mintToken } from "../dist/auth.js";
import { replay, send } from "./support/broker.mjs";
import { approve, outsideBroker } from "./support/outside_broker.mjs";
import { storage } from "./support/sqlite.mjs";
import { issueToken, listTokens, revoke } from "./support/tokens.mjs";
import { waitForLog } from "./support/wait.mjs";

test("the kill switch turns the sign-in off and ends each approval of an outside account", async (t) => {
  const { mf, secret, repo, account, exchange, access, login, log } = await outsideBroker(t);
  const outside = account("OutsideUser", 777);
  const waiting = account("WaitingUser", 778);
  for (const github of [outside, waiting]) assert.equal((await exchange(github)).status, 202);
  assert.equal((await access(secret, approve("OutsideUser"))).status, 200);
  const signed = await exchange(outside);
  assert.equal(signed.status, 201);

  const killed = await revoke(mf, secret, { all: true, reason: "test" });
  assert.equal(killed.status, 200);
  assert.deepEqual(killed.body, { revoked: [signed.body.token_id], login: "off", access_ended: ["OutsideUser"] });
  await waitForLog(
    log,
    /"what":"kill_switch","target":"each token of the channel: 1 revoked, sign-in off, 1 approvals ended","why":"test"/,
    "the kill_switch line",
  );
  await waitForLog(
    log,
    /"what":"access_revoke","target":"access for github:OutsideUser","why":"kill switch of the channel"/,
    "the access_revoke line",
  );

  // No account signs in, with or without push access.
  assert.equal(await login(), "off");
  assert.equal((await exchange(outside)).body.error.code, "login_disabled");
  repo.permissions = { pull: true, push: true, maintain: false, admin: false };
  assert.equal((await exchange(account("Writer", 900))).body.error.code, "login_disabled");
  assert.equal((await exchange(outside, {}, signed.body.token)).status, 403);
  repo.permissions = { pull: true, push: false, maintain: false, admin: false };

  // The admin secret opens the channel again. The approval does not come back with the sign-in.
  assert.equal(await login("on"), "on");
  assert.equal((await exchange(outside)).body.error.code, "access_revoked");
  assert.deepEqual(
    (await access(secret)).body.requests.map((row) => [row.login, row.state]),
    [
      ["WaitingUser", "pending"],
      ["OutsideUser", "revoked"],
    ],
  );
  assert.equal((await access(secret, approve("OutsideUser"))).status, 200);
  const again = await exchange(outside);
  assert.equal(again.status, 201);
  assert.equal((await send(mf, { body: "back" }, { token: again.body.token })).status, 201);

  // Each other revoke keeps the sign-in and the approvals.
  const answer = await revoke(mf, secret, { token_id: again.body.token_id });
  assert.deepEqual(answer.body, { revoked: [again.body.token_id] });
  assert.equal(await login(), "on");
  assert.equal((await exchange(outside)).status, 201);
});

test("a second kill switch and one of a channel with no sign-in give the same state", async (t) => {
  const { mf, secret, login } = await outsideBroker(t);
  assert.equal(await login("off"), "off");
  for (let n = 0; n < 2; n++) {
    const killed = await revoke(mf, secret, { all: true });
    assert.deepEqual(killed.body, { revoked: [], login: "off", access_ended: [] });
  }
  const fresh = await issueToken(mf, secret, "worker-one", "worker");
  assert.equal((await replay(mf, "", { token: fresh.token })).status, 200);
  assert.equal((await listTokens(mf, secret)).body.tokens.length, 1);
});

const NOW = Date.parse("2026-12-20T00:00:00.000Z");
const HOUR = 3_600_000;

/** The state that a broker before #642 keeps: sign-in on, and the given approvals with their decision times. */
async function older(approvals) {
  const db = storage();
  const audit = new AuditLog(db);
  const tokens = new TokenTable(db);
  const access = new AccessRequests(db, audit);
  ensureLoginPolicy(db.sql);
  db.sql.exec("INSERT INTO login_policy VALUES (1, 1, 0, 0)");
  for (const [id, login, decided] of approvals) {
    db.sql.exec(
      "INSERT INTO access_requests VALUES (?, ?, 'approved', 'worker', ?, ?, ?, 'admin secret', 1, ?)",
      id,
      login,
      `gh-${id}`,
      decided,
      decided,
      NOW + 1000 * HOUR,
    );
    const minted = await mintToken();
    const input = { agent: `gh-${id}`, role: "worker", limits: defaultLimits("worker"), ttl_days: 30 };
    assert.ok(tokens.issue(minted.id, minted.hash, input, `github:${login}`, NOW - HOUR).ok);
  }
  return {
    db,
    audit,
    finish: (now = NOW) => finishOldKillSwitch(db, audit, access, now),
    login: () => db.sql.exec("SELECT enabled FROM login_policy").toArray()[0].enabled,
    states: () => access.list().map((row) => [row.login, row.state]),
    live: () =>
      tokens
        .list(NOW)
        .filter((row) => row.state === "live")
        .map((row) => row.agent),
  };
}

test("the first start after an older broker completes its last kill switch, one time", async () => {
  const f = await older([
    [1, "Before", NOW - 9 * HOUR],
    [2, "After", NOW - 2 * HOUR],
  ]);
  const channel = "example/test";
  f.audit.record("admin secret", "kill_switch", "each token of the channel: 2 revoked", "x", NOW - 5 * HOUR, {
    channel,
    token_ids: [],
  });
  f.finish();
  // The approval of a time after the kill switch is a new decision: it stays.
  assert.equal(f.login(), 0);
  assert.deepEqual(f.states().sort(), [
    ["After", "approved"],
    ["Before", "revoked"],
  ]);
  assert.deepEqual(f.live(), ["gh-2"]);
  const [entry] = f.audit.entries({ op: "kill_switch" }, NOW);
  assert.deepEqual(
    [entry.who, entry.target, entry.channel],
    ["broker (update)", "each token of an ended approval: 1 revoked, sign-in off, 1 approvals ended", channel],
  );

  // An admin turns the sign-in on again. A later start does not change it.
  f.db.sql.exec("UPDATE login_policy SET enabled = 1");
  f.finish(NOW + HOUR);
  assert.equal(f.login(), 1);
});

test("the first start after an older broker changes nothing without a kill switch", async () => {
  const f = await older([[1, "Before", NOW - 9 * HOUR]]);
  f.finish();
  assert.deepEqual([f.login(), f.states(), f.live()], [1, [["Before", "approved"]], ["gh-1"]]);
  assert.deepEqual(f.audit.entries({}, NOW), []);
});
