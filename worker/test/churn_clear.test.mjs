// The clear of one item of the Churning box (issue #332): the clear rule on local SQLite, and the list and clear routes with their role check in local Miniflare. No Cloudflare account.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { ChurnClears, canClearChurn, churnBox } from "../dist/churn_clear.js";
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
  new ChurnClears(db).record("issue:5540", "web-console-maintainer", T0 + 10 * MIN);
  assert.deepEqual(keys(db, T0 + 11 * MIN), ["issue:7"], "only the cleared key leaves the box");
  assert.deepEqual(keys(db, T0 + 100 * MIN), ["issue:7"], "the clear holds while no new cycle comes");
  cycle(db, desk, "a", "issue:5540", T0 + 20 * MIN);
  const back = churnBox(db, [], undefined, T0 + 22 * MIN).find((item) => item.key === "issue:5540");
  assert.equal(back?.cycles, 4, "a new short cycle shows the key again with its count");
  assert.equal(back?.last_ms, T0 + 21 * MIN);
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
  for (const role of ["worker", "coordinator"]) {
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
