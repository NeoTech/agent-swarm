// The store of sealed runner secrets (NeoTech/agent-swarm#304, conditions C1 to C4 and C7 of docs/decisions/304-runner-enrolment.md, section 13.4), through Miniflare. Each secret is random and opens nothing.
import assert from "node:assert/strict";
import { test } from "node:test";
import { MessageLog } from "../dist/log.js";
import { AuditLog } from "../dist/audit.js";
import { RunnerService } from "../dist/runner_service.js";
import { BASE, auth, openStream, replay, startBroker } from "./support/broker.mjs";
import { prng, storage as sqliteStorage } from "./support/sqlite.mjs";
import { waitForLog } from "./support/wait.mjs";
import {
  ADMIN,
  CREATOR,
  HOST,
  approvedHost,
  call,
  config,
  hex,
  printOf,
  result,
  sealed,
  stored,
  turnOn,
} from "./support/runners.mjs";

async function ready(t, set = {}) {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  await turnOn(mf, set);
  await approvedHost(mf);
  return mf;
}
const entries = async (mf) =>
  (await (await mf.dispatchFetch(`${BASE}/audit`, { headers: auth(ADMIN) })).json()).entries;
const ofKind = async (mf, what) => (await entries(mf)).filter((entry) => entry.what === what);
const events = async (mf, name) =>
  (await replay(mf, "?limit=500", { agent: "r:reader" })).body.messages.filter((m) => m.event === name);

test("C1: the broker makes the unlock message itself, to the one host of the object, with the wrapped key only", async (t) => {
  const mf = await ready(t);
  const reader = await openStream(mf, { agent: "host-one:worker", subscribe: 0 });
  const runner = await stored(mf);
  await reader.until(() => reader.messages().some((m) => m.event === "runner_secret"), "the unlock event");
  reader.close();
  const [event, ...more] = await events(mf, "runner_secret");
  assert.equal(more.length, 0);
  assert.deepEqual([event.kind, event.from, event.to], ["event", "runner-maker", "host-one"]);
  const { secret } = runner;
  assert.equal(
    event.body,
    `v1 ${runner.id} ${secret.ephemeral_key} ${secret.wrap_nonce} ${secret.wrapped_key}`,
    "the body has a fixed form",
  );
  // No client can send this event: to all, to a group, or to another agent.
  for (const to of ["all", "group:ops", "host-two", "host-one"]) {
    const sent = await mf.dispatchFetch(`${BASE}/messages`, {
      method: "POST",
      headers: { ...auth(CREATOR), "Content-Type": "application/json" },
      body: JSON.stringify({ to, kind: "event", event: "runner_secret", body: event.body, nonce: "runner-nonce-1" }),
    });
    assert.equal(sent.status, 400, to);
  }
});

test("C2 and C4: only the host of the object picks it up; another agent sees an unknown object, with one audit line", async (t) => {
  const mf = await ready(t);
  await approvedHost(mf, "host-two:worker");
  const runner = await stored(mf);
  const pick = (who, id = runner.id) => call(mf, who, { op: "pickup", id });
  const unknown = await pick("host-two:worker", hex(16));
  for (const who of ["host-two:worker", "host-two:worker", CREATOR, ADMIN]) {
    const answer = await pick(who);
    assert.deepEqual([answer.status, answer.body], [unknown.status, unknown.body], "no proof that the object exists");
  }
  assert.deepEqual(result(await pick("r:reader")), [403, "forbidden"]);
  const lines = await ofKind(mf, "runner_secret_refused");
  assert.deepEqual(
    lines.map((line) => line.target).sort(),
    ["boss", "host-two", "runner-maker"].map((who) => `object ${runner.id.slice(0, 8)} asked by ${who}`),
  );
  const good = await pick(HOST);
  assert.equal(good.status, 200);
  assert.equal(good.headers.get("Cache-Control"), "no-store");
  assert.equal(good.body.ciphertext, runner.secret.ciphertext);
  assert.equal(good.body.sender_key, runner.secret.sender_key);
  assert.equal(good.body.wrapped_key, undefined, "the key goes with the message only");
});

test("C3: one pick-up, and no pick-up after the time of the broker clock", async (t) => {
  const mf = await ready(t);
  const runner = await stored(mf);
  // Ten requests at one time: one gets the secret.
  const answers = await Promise.all(Array.from({ length: 10 }, () => call(mf, HOST, { op: "pickup", id: runner.id })));
  assert.deepEqual(answers.map((answer) => answer.status).sort(), [200, ...Array(9).fill(404)]);
  assert.equal((await ofKind(mf, "runner_secret_pickup")).length, 1);
  const told = await events(mf, "runner");
  assert.ok(told.some((m) => m.to === "runner-maker" && m.body.endsWith("picked up") && !m.body.includes(runner.id)));
  for (const ttl of [0, 59, 3601, "900"])
    assert.equal((await call(mf, HOST, { op: "request", labels: ["pr-test"], ttl_seconds: ttl })).status, 400);
});

/** The service on a local SQLite with a clock that the test sets. */
function local() {
  const storage = sqliteStorage();
  const log = new MessageLog(storage);
  const audit = new AuditLog(storage);
  const service = new RunnerService(storage, audit, log);
  const sent = [];
  const as = (who, value, now) => {
    const [agent, role] = who.split(":");
    const caller = { agent, role, token: null, expires: null, limits: null, actor: `dev:${agent}` };
    const path = ["config", "approve", "grant", "revoke", "labels", "label_status"].includes(value.op) ? "/runners/admin" : "/runners";
    return service.serve(path, { channel: "NeoTech/Camcraft", value }, caller, now, (m) => sent.push(m));
  };
  return { storage, log, audit, service, as, sent };
}
const T0 = Date.parse("2026-12-11T10:00:00Z");

async function localHost(desk) {
  const key = hex(32);
  desk.as(ADMIN, { op: "config", set: { creator: "runner-maker", labels: ["pr-test"], max_per_host: 3 } }, T0);
  desk.as(HOST, { op: "enrol", public_key: key, fingerprint: printOf(key) }, T0);
  const ok = desk.as(ADMIN, { op: "approve", host: "host-one", fingerprint: printOf(key), labels: ["pr-test"] }, T0);
  assert.equal(ok.status, 200);
}

test("C3 and C4: an object that nobody picks up goes at its time, in the alarm or before it", async () => {
  for (const alarm of [true, false]) {
    const desk = local();
    await localHost(desk);
    const { id } = await desk.as(HOST, { op: "request", labels: ["pr-test"] }, T0).json();
    assert.equal(desk.as(CREATOR, { op: "put", id, runner_id: 9, secret: sealed() }, T0 + 1000).status, 201);
    const end = T0 + 900_000;
    assert.equal(desk.service.nextExpiry(), end + 1);
    desk.service.expire(end - 1, () => assert.fail("too early"));
    if (alarm) desk.service.expire(end + 1, (m) => desk.sent.push(m));
    // With a late alarm the pick-up itself finds the end.
    assert.equal(desk.as(HOST, { op: "pickup", id }, end).status, 404);
    const rows = desk.storage.sql.exec("SELECT secret, state, outcome FROM runners").toArray();
    assert.deepEqual({ ...rows[0] }, { secret: null, state: "ended", outcome: "expired" });
    const lines = desk.audit.entries({ op: "runner_secret_expire" }, end);
    assert.equal(lines.length, 1);
    assert.equal(lines[0].target, `object ${id.slice(0, 8)} for host-one, not picked up`);
    assert.ok(desk.sent.some((m) => m.event === "runner" && m.to === "runner-maker" && /expired/.test(m.body)));
    assert.equal(desk.service.nextExpiry(), null);
  }
});

test("an approval, a host that waits and a label order end at their time", async () => {
  const day = 86_400_000;
  const desk = local();
  await localHost(desk);
  const ask = (now) => desk.as(HOST, { op: "request", labels: ["pr-test"] }, now);
  assert.equal(ask(T0 + 90 * day - 1).status, 201);
  assert.equal(ask(T0 + 90 * day).status, 403);
  assert.equal(desk.service.nextExpiry(), T0 + 90 * day - 1 + 900_000 + 1, "the refused request left nothing");

  const key = hex(32);
  const wait = local();
  wait.as("new-host:worker", { op: "enrol", public_key: key, fingerprint: printOf(key) }, T0);
  const approve = (now) =>
    wait.as(ADMIN, { op: "approve", host: "new-host", fingerprint: printOf(key), labels: [] }, now).status;
  assert.equal(approve(T0 + 7 * day + 1), 404);

  const labels = local();
  await localHost(labels);
  const order = async () =>
    (await labels.as(ADMIN, { op: "labels", runner: "m", change: "add", labels: ["pr-test"] }, T0).json()).id;
  const [queued, planned] = [await order(), await order()];
  labels.as(CREATOR, { op: "label_plan", id: planned, old: [], new: ["pr-test"] }, T0);
  const code = async (id, now) => (await labels.as(ADMIN, { op: "label_status", id }, now).json()).code;
  assert.equal(await code(queued, T0 + 900_000 - 1), null);
  assert.equal(await code(queued, T0 + 900_000), "no_creator");
  assert.equal(await code(planned, T0 + 900_000), "unknown");
});

test("the limits: runners of a host and of the channel, creates in one hour, and only the creating agent stores", async (t) => {
  const mf = await ready(t, { max_per_host: 2, max_per_channel: 3 });
  await approvedHost(mf, "host-two:worker", ["pr-test"], { max: 1 });
  const ask = (who) => call(mf, who, { op: "request", labels: ["pr-test"] });
  const first = await ask(HOST);
  assert.equal((await ask(HOST)).status, 201);
  assert.deepEqual(result(await ask(HOST)), [429, "runner_limit"]);
  assert.equal((await ask("host-two:worker")).status, 201);
  assert.deepEqual(result(await ask("host-two:worker")), [429, "runner_limit"], "the approval has its own limit");
  await approvedHost(mf, "host-three:worker");
  assert.deepEqual(result(await ask("host-three:worker")), [429, "runner_limit"], "the channel limit");
  const put = { op: "put", id: first.body.id, runner_id: 3, secret: sealed() };
  for (const who of [HOST, ADMIN, "runner-maker:worker", "x:channel-admin"])
    assert.deepEqual(result(await call(mf, who, put)), [403, "forbidden"], who);
  assert.equal((await call(mf, "runner-maker:channel-admin", put)).status, 201);
  assert.deepEqual(result(await call(mf, CREATOR, put)), [409, "runner_state"], "one secret for one request");
  // An ended runner counts until the creating agent found it gone from GitHub.
  assert.equal((await call(mf, HOST, { op: "finish", id: first.body.id, outcome: "finished" })).status, 200);
  assert.deepEqual(result(await ask(HOST)), [429, "runner_limit"]);
  const settled = { op: "settle", id: first.body.id, outcome: "finished", clean: true, code: "gone" };
  assert.deepEqual(result(await call(mf, HOST, settled)), [403, "forbidden"]);
  assert.equal((await call(mf, CREATOR, settled)).status, 200);
  assert.equal((await ask(HOST)).status, 201);
  await config(mf, { creates_per_hour: 3, max_per_host: 16, max_per_channel: 64 });
  assert.deepEqual(result(await ask(HOST)), [429, "runner_rate"]);
});

test("a host removes its own runner only; an admin removes each one; a runner that the service did not make stays", async (t) => {
  const mf = await ready(t);
  await approvedHost(mf, "host-two:worker");
  const runner = await stored(mf);
  const remove = (who, name = runner.name) => call(mf, who, { op: "remove", name });
  assert.deepEqual(result(await remove("host-two:worker")), [403, "not_owner"]);
  assert.deepEqual(result(await remove("x:sender")), [403, "forbidden"]);
  assert.deepEqual(result(await remove(HOST, "mac-mini")), [404, "not_found"]);
  assert.equal((await remove(HOST)).status, 200);
  assert.equal((await remove(HOST)).status, 200, "a second remove changes nothing");
  assert.deepEqual(result(await call(mf, HOST, { op: "pickup", id: runner.id })), [404, "not_found"]);
  assert.equal((await ofKind(mf, "runner_remove")).length, 1);
  assert.equal((await ofKind(mf, "runner_secret_cancel")).length, 1);
  const work = (await call(mf, CREATOR, { op: "work" })).body;
  assert.deepEqual(work.ended.map((row) => [row.name, row.runner_id]), [[runner.name, 77]]);
  const second = await call(mf, HOST, { op: "request", labels: ["pr-test"] });
  assert.equal((await remove("chief:channel-admin", second.body.name)).status, 200);
  assert.deepEqual(result(await call(mf, "x:worker", { op: "status", id: second.body.id })), [404, "not_found"]);
  assert.equal((await call(mf, HOST, { op: "status", id: second.body.id })).body.outcome, "removed");
});

test("a repeated remove tells if GitHub can have the runner, also when 200 newer rows hide it from the list", async () => {
  const desk = local();
  await localHost(desk);
  const { id, name } = await desk.as(HOST, { op: "request", labels: ["pr-test"] }, T0).json();
  assert.equal(desk.as(CREATOR, { op: "put", id, runner_id: 9, secret: sealed() }, T0).status, 201);
  const remove = async () => (await desk.as(HOST, { op: "remove", name }, T0 + 1000).json()).clean;
  assert.equal(await remove(), false);
  for (let n = 0; n < 200; n++)
    desk.storage.sql.exec(
      "INSERT INTO runners (id, name, host, labels, state, clean, created_ms, changed_ms, expires_ms) VALUES (?, ?, 'host-one', '[]', 'ended', 1, ?, ?, ?)",
      hex(16),
      `newer-${n}`,
      T0 + 500,
      T0 + 500,
      T0 + 500,
    );
  const { runners } = await desk.as("r:reader", { op: "list" }, T0 + 1000).json();
  assert.equal(runners.length, 200);
  assert.ok(!runners.some((row) => row.name === name), "the list does not have it");
  assert.equal(await remove(), false, "GitHub can still have it");
  const settled = { op: "settle", id, outcome: "finished", clean: true, code: "gone" };
  assert.equal(desk.as(CREATOR, settled, T0 + 1000).status, 200);
  assert.equal(await remove(), true);
});

test("C7: a clear key, a bad form and a clear secret are refused before the store", async (t) => {
  const mf = await ready(t);
  const asked = await call(mf, HOST, { op: "request", labels: ["pr-test"] });
  const put = (change) =>
    call(mf, CREATOR, { op: "put", id: asked.body.id, runner_id: 1, secret: { ...sealed(), ...change } });
  const jit = Buffer.from(JSON.stringify({ ".runner": "e30=", ".credentials": "e30=" })).toString("base64");
  for (const change of [
    { wrapped_key: hex(32) },
    { wrapped_key: hex(48).toUpperCase() + "F" },
    { key: hex(32) },
    { ciphertext: "" },
    { ciphertext: jit },
    { ciphertext: hex(16 * 1024 + 17) },
    { nonce: hex(11) },
  ])
    assert.deepEqual(result(await put(change)), [400, "bad_request"], JSON.stringify(change).slice(0, 40));
  const huge = await put({ ciphertext: hex(30_000) });
  assert.equal(huge.status, 413);
  assert.deepEqual(result(await call(mf, HOST, { op: "enrol", public_key: hex(32), fingerprint: hex(32) })), [
    400,
    "bad_request",
  ]);
  for (const bad of ["{", "null", "[]", '"x"', "{}", '{"op":"toString"}', '{"op":"list","x":1}'])
    assert.equal((await call(mf, HOST, bad)).status, 400, bad);
  assert.equal((await put({ ciphertext: hex(16 * 1024 + 16) })).status, 201, "the largest secret");
  const get = await mf.dispatchFetch(`${BASE}/runners`, { headers: auth(HOST) });
  assert.equal(get.status, 405);
});

test("no part of the secret, the key or the full object id is in the audit, the list, the console or a log line", async (t) => {
  const out = [];
  const lines = () => out.join("");
  const stdio = (...streams) => streams.forEach((stream) => stream.on("data", (chunk) => out.push(String(chunk))));
  const mf = await startBroker({ stdio });
  t.after(() => mf.dispose());
  await turnOn(mf);
  await approvedHost(mf);
  const runner = await stored(mf);
  const waiting = JSON.stringify((await call(mf, "r:reader", { op: "list" })).body);
  const board = await (await mf.dispatchFetch(`${BASE}/console?after=0`, { headers: auth(ADMIN) })).text();
  await call(mf, HOST, { op: "pickup", id: runner.id });
  await call(mf, HOST, { op: "finish", id: runner.id, outcome: "finished" });
  // The Worker writes its log lines asynchronously (issue #223).
  await waitForLog(lines, '"what":"runner_gone"', "the last audit line");
  const texts = [waiting, board, JSON.stringify(await entries(mf)), lines()];
  const { wrapped_key, ephemeral_key, wrap_nonce, ...hidden } = runner.secret;
  for (const text of texts) for (const value of Object.values(hidden)) assert.ok(!text.includes(value));
  for (const text of [texts[0], texts[2], texts[3]])
    for (const value of [wrapped_key, ephemeral_key, wrap_nonce, runner.id]) assert.ok(!text.includes(value));
  // The channel log has the wrapped key (it opens nothing without the key of the host), and never the cipher text.
  const log = JSON.stringify((await replay(mf, "?limit=500", { agent: "r:reader" })).body);
  for (const value of Object.values(hidden)) assert.ok(!log.includes(value));
});

test("a backup has the events and no runner state; a restored channel asks for a new approval", async (t) => {
  const mf = await ready(t);
  const { id, secret } = await stored(mf);
  const admin = { ...auth(ADMIN), "Content-Type": "application/json" };
  const exported = await mf.dispatchFetch(`${BASE}/backup/export`, { headers: admin });
  assert.equal(exported.status, 200);
  const text = await exported.text();
  assert.ok(text.includes("runner_secret"), "the event is a message of the channel");
  for (const value of [secret.ciphertext, secret.sender_key]) assert.ok(!text.includes(value));
  const next = await startBroker();
  t.after(() => next.dispose());
  const restored = await next.dispatchFetch(`${BASE}/backup/restore`, { method: "POST", headers: admin, body: text });
  assert.equal(restored.status, 200, await restored.text());
  const list = (await call(next, "r:reader", { op: "list" })).body;
  assert.deepEqual([list.hosts, list.runners, list.settings.creator], [[], [], null]);
  assert.equal((await call(next, HOST, { op: "pickup", id })).status, 404);
});

test("property: no sequence of operations passes the limits, gives a secret two times or reuses a name", async () => {
  const random = prng(304);
  let total = 0;
  for (let round = 0; round < 12; round++) {
    const desk = local();
    await localHost(desk);
    let now = T0;
    const ids = [];
    const picked = new Set();
    // Mostly a runner that still counts, and at times an old or an unknown id.
    const any = () => {
      const open = desk.storage.sql.exec("SELECT id FROM runners WHERE clean = 0").toArray();
      const from = random() < 0.8 ? open.map((row) => row.id) : ids;
      return from[Math.floor(random() * from.length)] ?? hex(16);
    };
    for (let step = 0; step < 250; step++) {
      now += Math.floor(random() * 120_000);
      const act = Math.floor(random() * 7);
      if (act <= 1) {
        const answer = desk.as(HOST, { op: "request", labels: ["pr-test"] }, now);
        if (answer.status === 201) ids.push((await answer.json()).id);
      } else if (act === 2) desk.as(CREATOR, { op: "put", id: any(), runner_id: step + 1, secret: sealed() }, now);
      else if (act === 3) {
        const id = any();
        if (desk.as(HOST, { op: "pickup", id }, now).status === 200) {
          assert.ok(!picked.has(id), "one pick-up for each object");
          picked.add(id);
        }
      } else if (act === 4) desk.as(HOST, { op: "finish", id: any(), outcome: "finished" }, now);
      else if (act === 5)
        desk.as(CREATOR, { op: "settle", id: any(), outcome: "lost", clean: random() < 0.7, code: "lost" }, now);
      else if (random() < 0.3) desk.service.expire((now += 600_000), () => {});
      const rows = desk.storage.sql.exec("SELECT name, state, clean, secret, expires_ms FROM runners").toArray();
      assert.ok(rows.filter((row) => row.state !== "ended" || row.clean === 0).length <= 3);
      assert.equal(new Set(rows.map((row) => row.name)).size, rows.length);
      for (const row of rows) if (row.secret !== null) assert.equal(row.state, "stored");
    }
    total += picked.size;
  }
  assert.ok(total >= 12, `the walks reached the pick-up ${total} times`);
});
