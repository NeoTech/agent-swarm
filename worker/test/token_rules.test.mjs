// Unit tests of the token rules (worker/src/token_rules.ts): the role table, the token form, the credential of the Worker and the input of the token routes. Each test token is random.

import { test } from "node:test";
import { randomBytes } from "node:crypto";
import assert from "node:assert/strict";
import {
  DEFAULT_ROLE,
  LIMIT_CAPS,
  ROLES,
  TOKEN_RE,
  decodeCredential,
  defaultLimits,
  holdsToken,
  isReason,
  isLoginAlias,
  parseIssueBody,
  parseRevokeBody,
  permits,
} from "../dist/token_rules.js";
import { hashToken, mintToken } from "../dist/auth.js";
import { fakeToken } from "./support/tokens.mjs";

test("each role has only its actions", () => {
  const table = {
    reader: ["identify", "read", "list_leases", "presence", "stream"],
    sender: ["identify", "read", "list_leases", "presence", "stream", "send"],
    worker: ["identify", "read", "list_leases", "presence", "stream", "send", "notify", "lease"],
    coordinator: [
      "identify",
      "read",
      "list_leases",
      "presence",
      "stream",
      "send",
      "notify",
      "lease",
      "force_release",
      "audit",
    ],
    admin: [
      "identify",
      "read",
      "list_leases",
      "presence",
      "stream",
      "send",
      "notify",
      "lease",
      "force_release",
      "audit",
      "admin",
      "metrics",
      "recover",
      "report_main",
    ],
    "channel-admin": ["identify", "audit", "admin", "presence"],
    // The GitHub bridge (NeoTech/agent-swarm#202): its own route, the lease list and its role. Nothing else.
    bridge: ["identify", "list_leases", "bridge"],
    console: ["identify", "read", "list_leases", "send", "audit", "metrics", "presence", "console"],
    // The post-merge workflow (NeoTech/agent-swarm#190): it reports the result of a base and reads its role. Nothing else.
    "ci-reporter": ["identify", "report_main"],
  };
  assert.deepEqual(Object.keys(table), [...ROLES]);
  for (const role of ROLES) {
    for (const action of [
      "identify",
      "read",
      "list_leases",
      "bridge",
      "presence",
      "stream",
      "send",
      "notify",
      "lease",
      "force_release",
      "audit",
      "admin",
      "metrics",
      "recover",
      "console",
      "report_main",
    ]) {
      assert.equal(permits(role, action), table[role].includes(action), `${role} ${action}`);
    }
  }
});

test("a new token has the form, a random part and a SHA-256 hash", async () => {
  const one = await mintToken();
  const two = await mintToken();
  assert.match(one.token, TOKEN_RE);
  assert.equal(TOKEN_RE.exec(one.token)[1], one.id);
  assert.notEqual(one.token, two.token);
  assert.notEqual(one.id, two.id);
  assert.match(one.hash, /^[0-9a-f]{64}$/);
  assert.equal(one.hash, await hashToken(one.token));
  assert.ok(!one.token.includes(one.hash) && !one.hash.includes(one.id));
});

test("the token form is strict", () => {
  const good = fakeToken();
  assert.match(good, TOKEN_RE);
  for (const bad of [
    good.slice(1),
    `${good}x`,
    good.replace("coor1", "coor2"),
    good.toUpperCase(),
    ` ${good}`,
    good.replace(".", ":"),
    "dev:agent",
    "",
  ]) {
    assert.doesNotMatch(bad, TOKEN_RE, bad.length ? "variant" : "empty");
  }
  assert.ok(holdsToken(`see ${good} here`));
  assert.ok(!holdsToken("coor1.short.text and no token"));
});

test("the default limits follow the role", () => {
  assert.equal(defaultLimits("reader").messages_per_minute, 0);
  assert.equal(defaultLimits("reader").leases, 0);
  assert.equal(defaultLimits("sender").messages_per_minute, 60);
  assert.equal(defaultLimits("sender").leases, 0);
  assert.equal(defaultLimits("worker").leases, 8);
  assert.equal(defaultLimits("coordinator").leases, 32);
  assert.deepEqual(
    [
      defaultLimits("ci-reporter").messages_per_minute,
      defaultLimits("ci-reporter").streams,
      defaultLimits("ci-reporter").leases,
    ],
    [0, 0, 0],
    "a ci-reporter cannot send, stream or hold a lease",
  );
  for (const role of ROLES) {
    const limits = defaultLimits(role);
    for (const key of Object.keys(LIMIT_CAPS)) assert.ok(limits[key] <= LIMIT_CAPS[key], `${role} ${key}`);
  }
});

test("the issue request is validated", () => {
  const ok = parseIssueBody('{"agent":"m5-worker-2","role":"worker"}');
  assert.deepEqual(ok.value, { agent: "m5-worker-2", role: "worker", ttl_days: 90, limits: defaultLimits("worker") });
  const set = parseIssueBody(
    '{"agent":"a","role":"sender","ttl_days":1,"limits":{"messages_per_minute":3,"streams":1}}',
  );
  assert.equal(set.value.ttl_days, 1);
  assert.deepEqual(set.value.limits, { ...defaultLimits("sender"), messages_per_minute: 3, streams: 1 });
  // The checked value passes the check again: the channel object checks what the Worker sent.
  assert.deepEqual(parseIssueBody(JSON.stringify(set.value)).value, set.value);
  for (const bad of [
    "",
    "[]",
    "{",
    '{"role":"worker"}',
    '{"agent":"a","role":null}',
    '{"agent":"a","role":""}',
    '{"agent":"a","reason":""}',
    '{"agent":"a","reason":"two\\nlines"}',
    `{"agent":"a","reason":"${"x".repeat(201)}"}`,
    `{"agent":"a","reason":"see ${fakeToken()}"}`,
    '{"agent":"all","role":"worker"}',
    '{"agent":"broker","role":"worker"}',
    '{"agent":"Bad Agent","role":"worker"}',
    '{"agent":"a","role":"root"}',
    '{"agent":"a","role":"lease"}',
    '{"agent":"a","role":"worker","from":"b"}',
    '{"agent":"a","role":"worker","ttl_days":0}',
    '{"agent":"a","role":"worker","ttl_days":366}',
    '{"agent":"a","role":"worker","ttl_days":1.5}',
    '{"agent":"a","role":"worker","limits":[]}',
    '{"agent":"a","role":"worker","limits":{"streams":33}}',
    '{"agent":"a","role":"worker","limits":{"body_bytes":0}}',
    '{"agent":"a","role":"worker","limits":{"body_bytes":8193}}',
    '{"agent":"a","role":"worker","limits":{"messages_per_minute":-1}}',
    '{"agent":"a","role":"worker","limits":{"other":1}}',
  ]) {
    const result = parseIssueBody(bad);
    assert.equal(result.ok, false, bad);
    assert.equal(result.refusal.status, 400, bad);
  }
});

test("least privilege: a token with no named role is a reader", () => {
  const plain = parseIssueBody('{"agent":"fork-agent"}');
  assert.deepEqual(plain.value, { agent: "fork-agent", role: "reader", ttl_days: 90, limits: defaultLimits("reader") });
  assert.equal(DEFAULT_ROLE, ROLES[0], "the default role is the role with the least permission");
  assert.deepEqual(plain.value.limits, { messages_per_minute: 0, body_bytes: 8192, streams: 4, leases: 0 });
  const why = parseIssueBody('{"agent":"a","role":"worker","reason":"new session of m5"}');
  assert.equal(why.value.reason, "new session of m5");
  assert.deepEqual(parseIssueBody(JSON.stringify(why.value)).value, why.value);
});

test("a reason is one short line with no token", () => {
  for (const good of ["x", "the worker session ended", "a".repeat(200), "naïve 理由"])
    assert.equal(isReason(good), true, good);
  for (const bad of [
    "",
    "   ",
    "a".repeat(201),
    "two\nlines",
    "tab\there",
    "nul\u0000",
    "\ud800",
    7,
    null,
    undefined,
    `see ${fakeToken()}`,
  ]) {
    assert.equal(isReason(bad), false, String(bad));
  }
  assert.deepEqual(parseRevokeBody('{"all":true,"reason":"the channel leaked"}').value, {
    all: true,
    reason: "the channel leaked",
  });
  assert.deepEqual(parseRevokeBody('{"reason":"first","agent":"a"}').value, { agent: "a", reason: "first" });
  for (const bad of [
    '{"reason":"no target"}',
    '{"all":true,"reason":""}',
    '{"all":true,"reason":7}',
    `{"agent":"a","reason":"${fakeToken()}"}`,
  ]) {
    assert.equal(parseRevokeBody(bad).ok, false, bad);
  }
});

test("the token guard reads each text that it gets", () => {
  const token = fakeToken();
  assert.equal(holdsToken("plain", null, undefined, "file:docs/protocol.md"), false);
  assert.equal(holdsToken(), false);
  assert.equal(holdsToken("plain", `file:${token}`), true);
  assert.equal(holdsToken(null, JSON.stringify({ modules: [`crates/${token}/src`] })), true);
});

test("the revoke request has exactly one target", () => {
  assert.deepEqual(parseRevokeBody('{"token_id":"0123456789abcdef"}').value, { token_id: "0123456789abcdef" });
  assert.deepEqual(parseRevokeBody('{"agent":"m5-worker-2"}').value, { agent: "m5-worker-2" });
  assert.deepEqual(parseRevokeBody('{"all":true}').value, { all: true });
  for (const bad of [
    "{}",
    '{"all":false}',
    '{"all":"yes"}',
    '{"token_id":"xyz"}',
    '{"agent":"A B"}',
    '{"agent":"a","all":true}',
    '{"other":1}',
    "null",
    "x",
  ]) {
    assert.equal(parseRevokeBody(bad).ok, false, bad);
  }
});

test("the channel object accepts only a credential of a known form", () => {
  const hash = "a".repeat(64);
  assert.deepEqual(decodeCredential(JSON.stringify({ kind: "token", id: "0123456789abcdef", hash })), {
    kind: "token",
    id: "0123456789abcdef",
    hash,
  });
  assert.deepEqual(decodeCredential('{"kind":"dev","agent":"a","role":"admin"}'), {
    kind: "dev",
    agent: "a",
    role: "admin",
  });
  assert.deepEqual(decodeCredential('{"kind":"secret"}'), { kind: "secret" });
  for (const bad of [
    null,
    "",
    "x",
    "null",
    "[]",
    '{"kind":"token","id":"short","hash":"x"}',
    '{"kind":"dev","agent":"all","role":"admin"}',
    '{"kind":"dev","agent":"a","role":"root"}',
    '{"kind":"other"}',
  ]) {
    assert.equal(decodeCredential(bad), null, String(bad));
  }
});

test("login aliases reject both GitHub user token forms", () => {
  for (const prefix of ["gho_", "ghu_"]) {
    const token = `${prefix}${randomBytes(12).toString("hex")}`;
    assert.ok(!isLoginAlias(token));
  }
  assert.ok(isLoginAlias("worker-one"));
});
