// The clear of one item of the Churning box (issue #332): the clear rule on local SQLite, and the list and clear routes with their role check in local Miniflare. No Cloudflare account.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { AuditLog } from "../dist/audit.js";
import { ChurnClears, canClearChurn, churnBox, serveChurn } from "../dist/churn_clear.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { MessageLog } from "../dist/log.js";
import { BASE, auth, release, startBroker, take } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";

const CHANNEL = "example/test";
const MIN = 60_000;
const T0 = Date.parse("2026-12-05T20:00:00.000Z");
const work = (key) => ({ key, kind: "work", modules: [], pr: null, branch: null });

function cycle(db, desk, agent, key, start, minutes = 1) {
  assert.equal(desk.take(CHANNEL, agent, work(key), start).status, 201);
  assert.equal(desk.release(CHANNEL, agent, key, start + minutes * MIN).status, 200);
}
const keys = (db, now) => churnBox(db, [], undefined, now).map((item) => item.key);

test("a cleared key leaves the box; a new short cycle after the clear shows it again", () => {
  const db = storage();
  const desk = new LeaseDesk(db, new MessageLog(db), { ttlMs: 15 * MIN, reviewLimitMs: 90 * MIN });
  for (const minute of [0, 3, 6]) cycle(db, desk, "a", "issue:5540", T0 + minute * MIN);
  for (const minute of [0, 3, 6]) cycle(db, desk, "b", "issue:7", T0 + minute * MIN);
  assert.deepEqual(keys(db, T0 + 10 * MIN), ["issue:5540", "issue:7"]);
  new ChurnClears(db).record("issue:5540", T0 + 7 * MIN, "web-console-maintainer", T0 + 10 * MIN);
  assert.deepEqual(keys(db, T0 + 11 * MIN), ["issue:7"], "only the cleared key leaves the box");
  assert.deepEqual(keys(db, T0 + 100 * MIN), ["issue:7"], "the clear holds while no new cycle comes");
  cycle(db, desk, "a", "issue:5540", T0 + 20 * MIN);
  const back = churnBox(db, [], undefined, T0 + 22 * MIN).find((item) => item.key === "issue:5540");
  assert.equal(back?.cycles, 4, "a new short cycle shows the key again with its count");
  assert.equal(back?.last_ms, T0 + 21 * MIN);
});

function desk() {
  const db = storage();
  const log = new MessageLog(db);
  const lease = new LeaseDesk(db, log, { ttlMs: 15 * MIN, reviewLimitMs: 90 * MIN });
  const admin = { agent: "ops", role: "admin", actor: "ops (token 0123456789abcdef)", token: null, limits: null };
  const clear = (key, now) =>
    serveChurn("/churn/clear", { key }, admin, now, db, new WorkflowDesk(db, log), new AuditLog(db));
  return { db, lease, clear };
}

test("a release in the same millisecond as the clear shows the key again", async () => {
  const { db, lease, clear } = desk();
  for (const minute of [0, 3, 6]) cycle(db, lease, "a", "issue:5540", T0 + minute * MIN);
  const answer = await clear("issue:5540", T0 + 10 * MIN).json();
  assert.deepEqual(answer, { key: "issue:5540", cleared: true, cleared_ms: T0 + 10 * MIN, by: "ops" });
  assert.deepEqual(keys(db, T0 + 10 * MIN), []);
  assert.equal(lease.take(CHANNEL, "a", work("issue:5540"), T0 + 9.5 * MIN).status, 201);
  assert.equal(lease.release(CHANNEL, "a", "issue:5540", T0 + 10 * MIN).status, 200);
  assert.deepEqual(keys(db, T0 + 10 * MIN), ["issue:5540"]);
});

test("a long hold after the clear keeps the key out; a key out of the box is not stored", async () => {
  const { db, lease, clear } = desk();
  for (const minute of [0, 3, 6]) cycle(db, lease, "a", "issue:9", T0 + minute * MIN);
  assert.equal((await clear("issue:9", T0 + 8 * MIN).json()).cleared, true);
  cycle(db, lease, "b", "issue:9", T0 + 10 * MIN, 10);
  cycle(db, lease, "a", "issue:9", T0 + 21 * MIN);
  assert.deepEqual(keys(db, T0 + 23 * MIN), [], "the long hold ends the churn; one short hold does not churn");
  assert.deepEqual(await clear("issue:9", T0 + 24 * MIN).json(), { key: "issue:9", cleared: false });
  const stored = db.sql.exec("SELECT key, cleared_ms FROM churn_clears").toArray();
  assert.deepEqual(
    stored.map((row) => [row.key, row.cleared_ms]),
    [["issue:9", T0 + 8 * MIN]],
  );
});

test("the broker deletes a clear after 24 hours and keeps at most 2000 clears", () => {
  const db = storage();
  const clears = new ChurnClears(db);
  const count = () => Number(db.sql.exec("SELECT COUNT(*) AS n FROM churn_clears").toArray()[0].n);
  clears.record("issue:1", T0, "ops", T0);
  clears.record("issue:2", T0, "ops", T0 + 24 * 60 * MIN);
  assert.equal(count(), 2, "a clear of exactly 24 hours stays");
  clears.record("issue:3", T0, "ops", T0 + 24 * 60 * MIN + 1);
  assert.deepEqual([...clears.through().keys()].sort(), ["issue:2", "issue:3"]);
  for (let i = 10; i < 2010; i++) clears.record(`issue:${i}`, T0, "ops", T0 + 24 * 60 * MIN + i);
  assert.equal(count(), 2000);
  assert.equal(clears.through().has("issue:2"), false, "the oldest clears go first");
  assert.equal(clears.through().has("issue:2009"), true);
});

test("only an admin token or a person in a console with write access can clear", () => {
  const caller = (role, extra = {}) => ({ agent: "x", role, actor: "x", token: null, limits: null, ...extra });
  assert.equal(canClearChurn(caller("admin")), true);
  assert.equal(canClearChurn(caller("console", { fullDetails: true })), true);
  assert.equal(canClearChurn(caller("console")), true, "a GitHub console session");
  assert.equal(canClearChurn(caller("console", { fullDetails: false })), false, "a read-only web console");
  for (const role of ["reader", "sender", "worker", "coordinator", "channel-admin", "bridge", "ci-reporter"])
    assert.equal(canClearChurn(caller(role)), false, role);
});

async function broker(t) {
  const hash = (text) => createHash("sha256").update(text).digest("hex");
  const writer = randomBytes(32).toString("base64url"),
    viewer = randomBytes(32).toString("base64url");
  const mf = await startBroker({
    bindings: {
      COOR_WEB_CONSOLE_AUTH: `maintainer:${hash(writer)}`,
      COOR_WEB_CONSOLE_VIEW: `observer:${hash(viewer)}`,
    },
  });
  t.after(() => mf.dispose());
  const basic = (user, password) => ({
    Authorization: `Basic ${Buffer.from(`${user}:${password}`).toString("base64")}`,
  });
  const https = BASE.replace("http:", "https:");
  const call = async (path, headers, body) => {
    const answer = await mf.dispatchFetch(`${https}/${path}`, {
      method: body === undefined ? "GET" : "POST",
      headers: { ...headers, ...(body === undefined ? {} : { "Content-Type": "application/json" }) },
      ...(body === undefined ? {} : { body: typeof body === "string" ? body : JSON.stringify(body) }),
    });
    return { status: answer.status, body: await answer.json() };
  };
  for (const agent of ["uma-codex", "m3-codex", "uma-codex"]) {
    assert.equal((await take(mf, agent, { key: "issue:5540", kind: "work" })).status, 201);
    assert.equal((await release(mf, agent, "issue:5540")).status, 200);
  }
  return {
    mf,
    call,
    writer: basic("maintainer", writer),
    viewer: basic("observer", viewer),
    snapshotKeys: async () => (await call("console?after=0", basic("observer", viewer))).body.churn.map((i) => i.key),
  };
}

test("the routes: each reader lists the box; an agent token and a read-only console cannot clear", async (t) => {
  const { call, viewer, snapshotKeys } = await broker(t);
  const list = await call("churn", auth("m5-worker-1:reader"));
  assert.equal(list.status, 200);
  assert.deepEqual(
    list.body.churn.map((i) => [i.key, i.cycles, i.agents]),
    [["issue:5540", 3, ["uma-codex", "m3-codex"]]],
  );
  assert.equal((await call("churn", auth("m5-bridge:bridge"))).status, 403, "the bridge does not read release reasons");
  for (const role of ["worker", "coordinator", "channel-admin", "bridge"]) {
    const refused = await call("churn/clear", auth(`m5-${role}:${role}`), { key: "issue:5540" });
    assert.equal(refused.status, 403, role);
  }
  assert.equal((await call("churn/clear", viewer, { key: "issue:5540" })).status, 403, "read-only web console");
  assert.deepEqual(await snapshotKeys(), ["issue:5540"], "a refused clear changes nothing");
  for (const bad of [{}, { key: "issue:x" }, { key: "issue:5540", reason: "x" }, "[1]", "not json"])
    assert.equal((await call("churn/clear", auth("ops:admin"), bad)).status, 400, JSON.stringify(bad));
  assert.equal((await call("churn/clear?x=1", auth("ops:admin"), { key: "issue:5540" })).status, 400);
  assert.equal((await call("churn", auth("ops:admin"), {})).status, 405);
});

test("a person in the web console clears an item; the broker keeps the time and the actor", async (t) => {
  const { mf, call, writer, snapshotKeys } = await broker(t);
  const cleared = await call("churn/clear", writer, { key: "issue:5540" });
  assert.equal(cleared.status, 200, JSON.stringify(cleared.body));
  assert.equal(cleared.body.cleared, true);
  assert.equal(cleared.body.by, "web-console-maintainer");
  assert.equal(typeof cleared.body.cleared_ms, "number");
  assert.deepEqual(await snapshotKeys(), [], "the item leaves the console snapshot at once");
  assert.deepEqual((await call("churn", auth("m5-worker-1:reader"))).body.churn, []);
  const again = await call("churn/clear", auth("ops:admin"), { key: "issue:5540" });
  assert.deepEqual(again.body, { key: "issue:5540", cleared: false }, "a key that is not in the box changes nothing");
  const audit = await call("audit?op=churn_clear", auth("ops:admin"));
  assert.equal(audit.status, 200, JSON.stringify(audit.body));
  const entries = JSON.stringify(audit.body);
  assert.match(entries, /web-console:maintainer/);
  assert.match(entries, /issue:5540/);
  // A new short cycle after the clear shows the key again.
  assert.equal((await take(mf, "uma-codex", { key: "issue:5540", kind: "work" })).status, 201);
  assert.equal((await release(mf, "uma-codex", "issue:5540")).status, 200);
  assert.deepEqual(await snapshotKeys(), ["issue:5540"]);
});

test("an admin token clears an item", async (t) => {
  const { call, snapshotKeys } = await broker(t);
  const cleared = await call("churn/clear", auth("ops:admin"), { key: "issue:5540" });
  assert.equal(cleared.status, 200);
  assert.equal(cleared.body.by, "ops");
  assert.deepEqual(await snapshotKeys(), []);
});
