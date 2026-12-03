// The UPDATE order of NeoTech/agent-swarm#274 (docs/protocol.md, section 4): sender checks, the broker authority stamp, replay and backup, in local workerd through Miniflare. No Cloudflare account.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, auth, replay, send, startBroker, take } from "./support/broker.mjs";
import { consoleLogin, setup as consoleSetup } from "./support/console.mjs";
import { issueToken, newAdminSecret } from "./support/tokens.mjs";
import { BROKER_FEATURES } from "../dist/features.js";

const base = "https://localhost/v1/channels/example/repo";
const order = (nonce = "update-order-001", args = ["all"]) => ({
  kind: "command",
  command: { cmd: "update", args },
  body: `UPDATE ${args.join(" ")}`,
  to: "all",
  nonce,
});

async function setup(t) {
  const admin = newAdminSecret(),
    password = randomBytes(32).toString("base64url");
  const hash = createHash("sha256").update(password).digest("hex");
  const mf = await startBroker({
    devAuth: false,
    bindings: { COOR_ADMIN_SECRET: admin, COOR_WEB_CONSOLE_AUTH: `operator:${hash}`, COOR_WEB_CONSOLE_VIEW: `viewer:${hash}` },
  });
  t.after(() => mf.dispose());
  const console = (user, body) =>
    mf.dispatchFetch(`${base}/messages`, {
      method: "POST",
      headers: {
        Authorization: `Basic ${Buffer.from(`${user}:${password}`).toString("base64")}`,
        "Content-Type": "application/json",
      },
      body: JSON.stringify(body),
    });
  const token = async (agent, role) => (await issueToken(mf, admin, agent, role, {}, { base })).token;
  return { mf, admin, console, token };
}

test("the broker lists remote-update in its features", () => {
  assert.ok(BROKER_FEATURES.includes("remote-update"));
});

test("an admin token and the maintainer console send an update order with the authority stamp", async (t) => {
  const { mf, console, token } = await setup(t);
  const adminToken = await token("admin-one", "admin");
  const byAdmin = await send(mf, order("update-admin-001"), { token: adminToken, base });
  assert.equal(byAdmin.status, 201);
  assert.equal((await byAdmin.json()).authority, "admin");
  const byMaintainer = await console("operator", order("update-maint-001", ["worker-one"]));
  assert.equal(byMaintainer.status, 201);
  assert.equal((await byMaintainer.json()).authority, "maintainer");
  // A reader sees the stamp in the replay, so a listener can check it.
  const reader = await token("reader-one", "reader");
  const replayed = await replay(mf, "", { token: reader, base });
  assert.deepEqual(
    replayed.body.messages.map((m) => [m.command.args[0], m.authority]),
    [
      ["all", "admin"],
      ["worker-one", "maintainer"],
    ],
  );
});

test("each other sender of an update order gets 403 and nothing is stored", async (t) => {
  const { mf, console, token } = await setup(t);
  for (const role of ["reader", "sender", "worker", "coordinator", "channel-admin"]) {
    const response = await send(mf, order(`update-${role}-001`), { token: await token(`${role}-one`, role), base });
    assert.equal(response.status, 403, role);
  }
  assert.equal((await console("viewer", order("update-viewer-001"))).status, 403);
  const reader = await token("reader-two", "reader");
  assert.equal((await replay(mf, "", { token: reader, base })).body.messages.length, 0);
  // Other commands of a coordinator are not changed.
  const coordinator = await token("coordinator-two", "coordinator");
  const review = { ...order("review-coord-001"), command: { cmd: "review", args: ["42"] }, body: "review #42" };
  assert.equal((await send(mf, review, { token: coordinator, base })).status, 201);
});

test("the holder of coordinator:main cannot send an update order", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  const won = await take(mf, "coord-worker:worker", { key: "coordinator:main", kind: "coordinator", modules: [] });
  assert.equal(won.status, 201, JSON.stringify(won.body));
  const review = { ...order("review-holder-001"), command: { cmd: "review", args: ["42"] }, body: "review #42" };
  assert.equal((await send(mf, review, { agent: "coord-worker:worker" })).status, 201);
  assert.equal((await send(mf, order("update-holder-001"), { agent: "coord-worker:worker" })).status, 403);
});

test("a client cannot set the authority stamp, and the target must be all or one agent id", async (t) => {
  const { mf, token } = await setup(t);
  const adminToken = await token("admin-one", "admin");
  const forged = await send(mf, { ...order("update-forged-001"), authority: "admin" }, { token: adminToken, base });
  assert.equal(forged.status, 400);
  const msg = await send(mf, { kind: "msg", body: "UPDATE all", to: "all", nonce: "update-text-001", authority: "admin" }, { token: adminToken, base });
  assert.equal(msg.status, 400);
  for (const args of [[], ["all", "x"], ["group:worker"], ["Bad Agent"]]) {
    const response = await send(mf, order(`update-bad-${args.length}-${String(args[0]).length}`, args), { token: adminToken, base });
    assert.equal(response.status, 400, JSON.stringify(args));
  }
  // A plain text order has no stamp.
  const plain = await send(mf, { kind: "msg", body: "UPDATE all", to: "all", nonce: "update-text-002" }, { token: adminToken, base });
  assert.equal(plain.status, 201);
  assert.equal((await plain.json()).authority, undefined);
});

test("backup keeps the stamp and restore refuses a stamp on any other message", async (t) => {
  const { mf, admin, token } = await setup(t);
  const adminToken = await token("admin-one", "admin");
  assert.equal((await send(mf, order(), { token: adminToken, base })).status, 201);
  const exported = await mf.dispatchFetch(`${base}/backup/export`, { headers: { Authorization: `Bearer ${adminToken}` } });
  const snapshot = await exported.json();
  const restore = async (body) => {
    const target = await startBroker({ devAuth: false, bindings: { COOR_ADMIN_SECRET: admin } });
    t.after(() => target.dispose());
    const access = (await issueToken(target, admin, "admin-one", "admin", {}, { base })).token;
    const response = await target.dispatchFetch(`${base}/backup/restore`, {
      method: "POST",
      headers: { Authorization: `Bearer ${access}`, "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    return { status: response.status, target, access };
  };
  const good = await restore(snapshot);
  assert.equal(good.status, 200);
  const replayed = await replay(good.target, "", { token: good.access, base });
  assert.equal(replayed.body.messages[0].authority, "admin");
  const extra = JSON.parse(snapshot.messages[0].extra);
  for (const patch of [
    { authority: "root" },
    { command: { cmd: "review", args: ["42"] } },
    { command: { cmd: "update", args: ["all", "x"] } },
  ]) {
    const bad = structuredClone(snapshot);
    bad.messages[0].extra = JSON.stringify({ ...extra, ...patch });
    // The broker refuses each bad snapshot with one generic 409 answer.
    assert.equal((await restore(bad)).status, 409, JSON.stringify(patch));
  }
});

test("a local test identity with the admin role can send an order", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  const response = await mf.dispatchFetch(`${BASE}/messages`, {
    method: "POST",
    headers: { ...auth("ops-admin:admin"), "Content-Type": "application/json" },
    body: JSON.stringify(order("update-local-001")),
  });
  assert.equal(response.status, 201);
  assert.equal((await response.json()).authority, "admin");
});

// A GitHub console session is a `console` token with no web login (no legacySender): it has no
// write access of COOR_WEB_CONSOLE_AUTH. Even a GitHub repository admin must not get the maintainer stamp.
test("a GitHub console session gets 403 for an update order and nothing is stored", async (t) => {
  const { call, login, permission } = await consoleSetup(t);
  for (const [name, value] of [
    ["admin", { pull: true, push: true, maintain: false, admin: true }],
    ["maintain", { pull: true, push: true, maintain: true, admin: false }],
  ]) {
    permission(value);
    const session = await consoleLogin(login);
    const response = await call("messages", session.token, order(`update-session-${name}-001`));
    assert.equal(response.status, 403, name);
    const feed = await (await call("console?after=0", session.token)).json();
    assert.equal(feed.messages.length, 0, `${name}: the order is not stored`);
  }
});
