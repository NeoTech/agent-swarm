// Who can send and end a FREEZE (NeoTech/agent-swarm#523, docs/protocol.md section 4): each role, the typed command, the web console, the broker mark, replay and backup, in local workerd through Miniflare. No Cloudflare account.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { release, replay, send, startBroker, take } from "./support/broker.mjs";
import { consoleLogin, setup as consoleSetup } from "./support/console.mjs";
import { issueToken, newAdminSecret } from "./support/tokens.mjs";
import { sendChannel } from "../dist/channel_send.js";
import { freezeWord } from "../dist/freeze_rule.js";
import { RETENTION_MS } from "../dist/protocol.js";
import { channel } from "./support/backup.mjs";

const base = "https://localhost/v1/channels/example/repo";
let nonces = 0;
const text = (body, extra = {}) => ({ to: "all", body, nonce: `freeze-role-${++nonces}`, ...extra });
const command = (cmd) => text(cmd, { kind: "command", command: { cmd, args: [] } });

async function setup(t) {
  const admin = newAdminSecret(),
    password = randomBytes(32).toString("base64url");
  const hash = createHash("sha256").update(password).digest("hex");
  const mf = await startBroker({
    devAuth: false,
    bindings: { COOR_ADMIN_SECRET: admin, COOR_WEB_CONSOLE_AUTH: `operator:${hash}` },
  });
  t.after(() => mf.dispose());
  const web = (body) =>
    mf.dispatchFetch(`${base}/messages`, {
      method: "POST",
      headers: {
        Authorization: `Basic ${Buffer.from(`operator:${password}`).toString("base64")}`,
        "Content-Type": "application/json",
      },
      body: JSON.stringify(body),
    });
  const token = async (agent, role) => (await issueToken(mf, admin, agent, role, {}, { base })).token;
  const post = async (bearer, message) => {
    const response = await send(mf, message, { token: bearer, base });
    return { status: response.status, body: await response.json() };
  };
  return { mf, admin, web, token, post };
}

test("the freeze word is the first word of a text or the name of a typed command", () => {
  for (const body of ["FREEZE", "  FREEZE now", "FREEZE: now", "FREEZE!!", "\u0085FREEZE", "FREEZE\u3000all"])
    assert.equal(freezeWord({ body }), "FREEZE", JSON.stringify(body));
  assert.equal(freezeWord({ body: "UNFREEZE." }), "UNFREEZE");
  for (const body of ["freeze", "FREEZER", "HOLD FREEZE", "DIRECT FREEZE", "STOP", "\ufeffFREEZE", ""])
    assert.equal(freezeWord({ body }), null, JSON.stringify(body));
  assert.equal(freezeWord({ kind: "command", body: "x", command: { cmd: "freeze", args: [] } }), "FREEZE");
  assert.equal(freezeWord({ kind: "command", body: "FREEZE", command: { cmd: "next", args: [] } }), null);
  assert.equal(freezeWord({ kind: "ack", body: "FREEZE" }), null);
});

test("an admin, a coordinator and the web console send and end a FREEZE, with the broker mark", async (t) => {
  const { mf, web, token, post } = await setup(t);
  for (const role of ["admin", "coordinator"]) {
    const bearer = await token(`${role}-one`, role);
    for (const message of [text("FREEZE now"), text("UNFREEZE"), command("freeze"), command("unfreeze")]) {
      const answer = await post(bearer, message);
      assert.equal(answer.status, 201, `${role} ${message.body}`);
      assert.equal(answer.body.may_freeze, true, `${role} ${message.body}`);
    }
  }
  for (const body of ["FREEZE", "UNFREEZE"]) {
    const answer = await web(text(body));
    assert.equal(answer.status, 201, body);
    assert.equal((await answer.json()).may_freeze, true, body);
  }
  // A different text of the same sender has no mark, and the replay keeps each mark.
  const reader = await token("reader-one", "reader");
  const plain = await post(await token("boss", "admin"), text("HOLD all"));
  assert.equal(plain.body.may_freeze, undefined);
  const messages = (await replay(mf, "", { token: reader, base })).body.messages;
  assert.equal(messages.length, 11);
  assert.deepEqual(
    messages.filter((m) => m.may_freeze !== true).map((m) => m.body),
    ["HOLD all"],
  );
});

test("a lower role gets 403 with what to do, nothing is stored, and HOLD is as before", async (t) => {
  const { mf, token, post } = await setup(t);
  for (const role of ["sender", "worker"]) {
    const bearer = await token(`${role}-one`, role);
    for (const [message, word] of [
      [text("FREEZE now"), "FREEZE"],
      [text("FREEZE: red main", { to: "admin-one" }), "FREEZE"],
      [text("UNFREEZE"), "UNFREEZE"],
      [command("freeze"), "FREEZE"],
      [command("unfreeze"), "UNFREEZE"],
    ]) {
      const answer = await post(bearer, message);
      assert.equal(answer.status, 403, `${role} ${message.body}`);
      assert.equal(answer.body.error.code, "forbidden");
      assert.match(answer.body.error.message, new RegExp(`^the ${word} had no effect: .*Ask the coordinator\\.`));
      assert.equal(answer.body.error.message.includes("send HOLD all."), word === "FREEZE");
    }
    for (const body of ["HOLD all", "GO", "STOP all"]) {
      const answer = await post(bearer, text(body));
      assert.equal(answer.status, 201, `${role} ${body}`);
      assert.equal(answer.body.may_freeze, undefined);
    }
    const forged = await post(bearer, text("FREEZE", { may_freeze: true }));
    assert.equal(forged.status, 400);
    assert.match(forged.body.error.message, /set by the broker only/);
  }
  const reader = await token("reader-one", "reader");
  const bodies = (await replay(mf, "", { token: reader, base })).body.messages.map((m) => m.body);
  assert.deepEqual(bodies, ["HOLD all", "GO", "STOP all", "HOLD all", "GO", "STOP all"]);
});

test("the holder of coordinator:main sends a FREEZE as the coordinator", async (t) => {
  const { mf, token, post } = await setup(t);
  const bearer = await token("fleet-a", "worker");
  assert.equal((await post(bearer, text("FREEZE"))).status, 403);
  const lease = await take(mf, "fleet-a", { key: "coordinator:main", kind: "coordinator" }, { token: bearer, base });
  assert.equal(lease.status, 201);
  const answer = await post(bearer, text("FREEZE"));
  assert.equal(answer.status, 201);
  assert.equal(answer.body.may_freeze, true);
  // A retry after the end of the lease gets the stored message, as docs/protocol.md section 6 says; a new one is refused.
  const kept = [text("FREEZE again"), command("freeze")];
  const first = [];
  for (const message of kept) first.push((await post(bearer, message)).body);
  assert.equal((await release(mf, "fleet-a", "coordinator:main", { token: bearer, base })).status, 200);
  for (const [n, message] of kept.entries()) {
    const retry = await post(bearer, message);
    assert.equal(retry.status, 200, message.body);
    assert.deepEqual(retry.body, first[n], message.body);
  }
  for (const message of [text("FREEZE"), command("freeze"), command("next")])
    assert.equal((await post(bearer, message)).status, 403, message.body);
});

test("a backup keeps the mark, and a restore refuses a mark that the broker does not write", async (t) => {
  const { mf, admin, token, post } = await setup(t);
  const bearer = await token("admin-one", "admin");
  for (const message of [text("FREEZE now"), command("unfreeze")])
    assert.equal((await post(bearer, message)).status, 201);
  const exported = await mf.dispatchFetch(`${base}/backup/export`, { headers: { Authorization: `Bearer ${bearer}` } });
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
  const { messages } = (await replay(good.target, "", { token: good.access, base })).body;
  assert.deepEqual(
    messages.map((m) => m.may_freeze),
    [true, true],
  );
  const bad = structuredClone(snapshot);
  bad.messages[0].extra = JSON.stringify({ ...JSON.parse(bad.messages[0].extra), may_freeze: false });
  assert.equal((await restore(bad)).status, 409);
});

test("a GitHub console session cannot send a FREEZE, as it cannot send a command", async (t) => {
  const { call, login, permission } = await consoleSetup(t);
  permission({ pull: true, push: true, maintain: false, admin: true });
  const session = await consoleLogin(login);
  const response = await call("messages", session.token, text("FREEZE"));
  assert.equal(response.status, 403);
});

test("a FREEZE that comes again after the retention is new, also before the cleanup, so it gets the refusal", () => {
  const { db, log } = channel();
  const start = Date.parse("2026-11-01T00:00:00.000Z");
  // As a broker from before #523 stored it.
  log.append({ channel: "example/repo", from: "worker-one", to: "all", body: "FREEZE", nonce: "old-freeze" }, start);
  const again = (now) =>
    sendChannel(
      { channel: "example/repo", to: "all", body: "FREEZE", nonce: "old-freeze" },
      { agent: "worker-one", role: "worker" },
      now,
      db,
      log,
      { sendRefusal: () => null },
      { operator: () => undefined, seen: () => {} },
      { record: () => {} },
      () => {},
    );
  // Inside the retention the answer is the stored message, with no mark.
  assert.equal(again(start + RETENTION_MS).status, 200);
  assert.equal(log.lastSeq(), 1);
  assert.equal(again(start + RETENTION_MS + 1).status, 403);
  assert.equal(log.lastSeq(), 1);
});
