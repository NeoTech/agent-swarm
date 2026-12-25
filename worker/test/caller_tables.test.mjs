// Unit tests of the limits for each caller: address windows, the share of one GitHub account and the HTTP metric counts. They use local SQLite and a fake namespace; no network.

import assert from "node:assert/strict";
import { test } from "node:test";
import worker from "../dist/index.js";
import { ACCOUNT_SHARE, tableUse } from "../dist/account_share.js";
import { AuditLog } from "../dist/audit.js";
import { mintToken } from "../dist/auth.js";
import { CallerWindow, addressKey } from "../dist/caller_window.js";
import { PUBLIC_HEALTH_LIMIT } from "../dist/health.js";
import { httpTotals, recordHttp } from "../dist/http_metrics.js";
import { LoginDesk } from "../dist/login_desk.js";
import { Profiles } from "../dist/profiles.js";
import { defaultLimits } from "../dist/token_rules.js";
import { TokenTable } from "../dist/token_table.js";
import { LeaseTable } from "../dist/lease_table.js";
import { MessageLog } from "../dist/log.js";
import { ConsoleDesk } from "../dist/console_desk.js";
import { WriteBudget } from "../dist/write_budget.js";
import { storage } from "./support/sqlite.mjs";

const DAY = 86_400_000;
const from = (address) => new Request("https://broker.test/health", { headers: { "CF-Connecting-IP": address } });

test("the address key is the IPv4 address or the /64 network of IPv6", () => {
  for (const [address, key] of [
    ["192.0.2.1", "192.0.2.1"],
    ["::ffff:192.0.2.1", "192.0.2.1"],
    ["2001:db8:0:1:2:3:4:5", "2001:db8:0:1::/64"],
    ["2001:0DB8:0000:0001::9", "2001:db8:0:1::/64"],
    ["2001:db8::1", "2001:db8:0:0::/64"],
    ["2001:db8:0:1::192.0.2.1", "2001:db8:0:1::/64"],
    ["::1", "0:0:0:0::/64"],
    ["bad address", ""],
  ])
    assert.equal(addressKey(from(address)), key, address);
  assert.equal(addressKey(new Request("https://broker.test/")), "");
});

test("a window counts each key, starts again after its time and has a bounded table", () => {
  const window = new CallerWindow(2, 1000, 3);
  for (const now of [0, 1]) {
    assert.equal(window.wait("a", now), 0);
    window.count("a", now);
  }
  assert.equal(window.wait("a", 2), 1);
  assert.equal(window.wait("b", 2), 0);
  assert.equal(window.wait("a", 1000), 0);
  window.count("a", 1000);
  assert.equal(window.wait("a", 1001), 0);
  // Two open windows take the last places: a new key is not counted, and an ended window gives its place.
  for (const key of ["b", "c", "d", "d"]) window.count(key, 1500);
  assert.equal(window.wait("d", 1500), 0);
  for (const _ of [1, 2]) window.count("d", 2000);
  assert.equal(window.wait("d", 2000), 1);
});

test("public health answers a new address when many addresses asked", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 0 });
  const env = {
    CHANNEL: {
      idFromName: (name) => name,
      get: (name) => ({
        fetch: async () =>
          name === "_probe"
            ? Response.json({ last_seq: 0, broker_time: new Date().toISOString() })
            : new Response(null, { status: 204 }),
      }),
    },
  };
  const get = async (address) => (await worker.fetch(from(address), env)).status;
  for (let i = 0; i < 4100; i++) assert.equal(await get(`10.0.${i >> 8}.${i & 255}`), 200);
  assert.equal(await get("192.0.2.1"), 200);
  t.mock.timers.tick(20_000);
  // The addresses of one /64 network are one client.
  for (let i = 0; i < PUBLIC_HEALTH_LIMIT; i++) assert.equal(await get(`2001:db8::${i + 1}`), 200);
  assert.equal(await get("2001:db8::ffff"), 429);
  assert.equal(await get("2001:db8:0:1::1"), 200);
});

test("answers with no channel are stored together, and the totals have each one", async () => {
  const stored = [];
  const env = {
    CHANNEL: {
      idFromName: (name) => name,
      get: () => ({
        fetch: async (url, init) => {
          if (init === undefined) return Response.json({ stored: stored.length });
          stored.push(JSON.parse(init.body));
          return new Response(null, { status: 204 });
        },
      }),
    },
  };
  const later = [];
  const ctx = { waitUntil: (work) => later.push(work) };
  const request = new Request("http://localhost/v1/channels/example/repo/messages");
  for (let i = 0; i < 50; i++) await recordHttp(request, 401, env, ctx);
  assert.equal(stored.length, 0);
  assert.equal(later.length, 1);
  assert.deepEqual(await httpTotals(env), { stored: 1 });
  assert.deepEqual(stored, [{ route: "messages", status: 401, send: false, count: 50 }]);
  await recordHttp(request, 401, env, ctx);
  await Promise.all(later);
  assert.equal(stored.at(-1).count, 1);
});

test("the calls of a stream and of a web login have their own windows", () => {
  const budget = new WriteBudget();
  const token = { token: "one", limits: { messages_per_minute: 60 } };
  for (let i = 0; i < 300; i++) assert.equal(budget.spend(token, "/lease/take", 0), null);
  assert.equal(budget.spend(token, "/lease/take", 0).status, 429);
  for (let i = 0; i < 240; i++) assert.equal(budget.frame("one", 0), null);
  assert.equal(budget.frame("one", 0).code, "rate_limited");
  assert.equal(budget.frame("one", 60_000), null);
  const web = { token: null, limits: null, legacySender: "web-console:person" };
  for (let i = 0; i < 240; i++) assert.equal(budget.spend(web, "/churn/clear", 0), null);
  assert.equal(budget.spend(web, "/churn/clear", 0).status, 429);
  // The admin secret and the local test identity have no limit.
  for (let i = 0; i < 1000; i++)
    assert.equal(budget.spend({ token: null, limits: null }, "/tokens/issue", 0), null);
});

async function fixture(now) {
  const store = storage();
  const log = new MessageLog(store);
  const tokens = new TokenTable(store);
  new LeaseTable(store);
  new ConsoleDesk(store, log);
  const audit = new AuditLog(store);
  const profiles = new Profiles(store);
  const desk = new LoginDesk(store.sql, tokens, audit, profiles);
  desk.configure({ login: "on" });
  const insert = (agent, id, expires = now + 30 * DAY) =>
    store.sql.exec(
      "INSERT INTO tokens (id, hash, agent, role, issued_ms, expires_ms, issued_by, rate, body_bytes, streams, leases) VALUES (?, ?, ?, 'worker', ?, ?, 'github:busy', 60, 8192, 4, 8)",
      id,
      "0".repeat(64),
      agent,
      now,
      expires,
    );
  const profile = (agent, purpose = "") =>
    store.sql.exec("INSERT INTO agent_profiles (agent, owner, purpose) VALUES (?, 'busy', ?)", agent, purpose);
  const login = async (account, agent) => {
    const { id, hash } = await mintToken();
    const value = { channel: "example/repo", account, login: `user-${account}`, permission: "push", id, hash, agent };
    const { response } = desk.handle("/login/issue", value, now);
    return { status: response.status, code: (await response.json()).error?.code };
  };
  const count = () => Number(store.sql.exec("SELECT COUNT(*) AS n FROM agent_profiles").toArray()[0].n);
  return { store, tokens, audit, profiles, insert, profile, login, count };
}
const id = (number) => number.toString(16).padStart(16, "0");

test("one GitHub account can use half of the profiles and of the live tokens", async () => {
  const now = Date.now();
  const { insert, profile, login, profiles } = await fixture(now);
  for (let i = 0; i < ACCOUNT_SHARE; i++) {
    insert(`gh-1.agent-${i}`, id(i));
    profile(`gh-1.agent-${i}`);
  }
  assert.deepEqual(await login(1, "new"), { status: 409, code: "profile_limit" });
  assert.deepEqual(await login(1, "agent-1"), { status: 409, code: "token_limit" });
  assert.equal((await login(2, "new")).status, 201);
  assert.equal(profiles.available("agent-of-an-admin", now), true);
  assert.deepEqual(tableUse(["gh-1", "gh-1.a", "gh-10.a", "gh-x", "other"], "gh-1.b"), { own: 2, total: 5 });
});

test("a channel that one account filled in an older version takes other accounts at once", async () => {
  const now = Date.now();
  const { insert, profile, login, profiles, audit } = await fixture(now);
  for (let i = 0; i < 512; i++) {
    insert(`gh-1.agent-${i}`, id(i));
    profile(`gh-1.agent-${i}`, "in use");
  }
  assert.equal((await login(2, "new")).status, 201);
  assert.equal(profiles.available("worker", now), true);
  const admin = { agent: "", actor: "admin secret", role: "admin", token: null, expires: null, limits: null };
  const listed = await profiles.serve("GET", null, null, admin, false, now, audit).json();
  assert.ok(listed.profiles.some((entry) => entry.agent_id === "gh-2.new"));
});

test("at a limit, a profile that only an ended login made gives its place", async () => {
  const now = Date.now();
  const { insert, profile, login, count, profiles, store } = await fixture(now);
  for (let i = 0; i < ACCOUNT_SHARE; i++) {
    insert(`gh-1.agent-${i}`, id(i), i < 10 ? now + DAY : now - 1);
    profile(`gh-1.agent-${i}`, i === 20 ? "kept text" : "");
  }
  store.sql.exec("INSERT INTO agent_aliases VALUES ('gh-1.agent-21', 'Pilot')");
  assert.equal((await login(1, "new")).status, 201);
  // Ten live agents, one with a text, one with a name and the new one.
  assert.equal(count(), 13);
  assert.equal(profiles.metadata("gh-1.agent-20").purpose, "kept text");
  // Below the limit nothing goes.
  insert("gh-1.ended", id(9000), now - 1);
  profile("gh-1.ended");
  assert.equal((await login(1, "newer")).status, 201);
  assert.equal(count(), 15);
});

test("an admin removes a profile, and the agent keeps its token", async () => {
  const now = Date.now();
  const { insert, profiles, audit, tokens } = await fixture(now);
  insert("worker", id(1));
  for (let i = 0; i < 512; i++) profiles.assign(i === 0 ? "worker" : `worker-${i}`, "ExampleUser", now);
  const admin = { agent: "", actor: "admin secret", role: "admin", token: null, expires: null, limits: null };
  const remove = (agent) => profiles.serve("DELETE", null, agent, admin, false, now, audit).status;
  assert.equal(profiles.available("new", now), false);
  assert.equal(remove("worker"), 200);
  assert.equal(profiles.available("new", now), true);
  assert.equal(remove("worker"), 404);
  assert.equal(remove(null), 400);
  assert.equal(profiles.serve("DELETE", null, "worker-1", admin, true, now, audit).status, 405);
  assert.equal(tokens.list(now).length, 1);
  assert.equal(audit.entries({}, now).filter((entry) => entry.what === "profile_remove").length, 1);
  assert.equal(defaultLimits("worker").messages_per_minute, 60);
});
