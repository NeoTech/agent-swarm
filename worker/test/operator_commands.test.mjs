// Operator command checks from docs/protocol.md; local Miniflare and generated credentials only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { startBroker, send, replay, openStream } from "./support/broker.mjs";
import { issueToken, newAdminSecret } from "./support/tokens.mjs";
import { parseSendBody } from "../dist/validate.js";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const base = "https://localhost/v1/channels/example/repo";
const command = (nonce = "command-test-001") => ({
  kind: "command",
  command: { cmd: "review", args: ["42"] },
  body: "review #42",
  to: "all",
  nonce,
});
async function setup(t) {
  const admin = newAdminSecret(),
    password = randomBytes(32).toString("base64url");
  const hash = createHash("sha256").update(password).digest("hex");
  const mf = await startBroker({
    devAuth: false,
    bindings: {
      COOR_ADMIN_SECRET: admin,
      COOR_WEB_CONSOLE_AUTH: `operator:${hash}`,
      COOR_WEB_CONSOLE_VIEW: `viewer:${hash}`,
    },
  });
  t.after(() => mf.dispose());
  const headers = (user) => ({ Authorization: `Basic ${Buffer.from(`${user}:${password}`).toString("base64")}` });
  const call = (path, user = "operator", body) =>
    mf.dispatchFetch(`${base}/${path}`, {
      headers: { ...headers(user), "Content-Type": "application/json" },
      ...(body === undefined ? {} : { method: "POST", body: JSON.stringify(body) }),
    });
  const access = await issueToken(mf, admin, "operator-agent", "admin", {}, { base });
  return { mf, admin, password, call, access: access.token };
}

test("full web users send commands once, with sender audit and durable threaded replies", async (t) => {
  const { mf, admin, call, access } = await setup(t);
  const worker = await issueToken(mf, admin, "worker-one", "worker", {}, { base });
  const stream = await openStream(mf, { token: worker.token, base, subscribe: 0 });
  t.after(() => stream.close());
  const accepted = await call("messages", "operator", command());
  assert.equal(accepted.status, 201);
  const stored = await accepted.json();
  assert.equal(stored.kind, "command");
  assert.deepEqual(stored.command, command().command);
  assert.equal(stored.from, "web-console-operator");
  assert.equal((await call("messages", "operator", command())).status, 200);
  const reply = await send(mf, { body: "Review starts now", reply_to: stored.seq }, { token: worker.token, base });
  assert.equal(reply.status, 201);
  await stream.until(() => stream.messages().length === 2);
  assert.equal(stream.messages()[1].reply_to, stored.seq);
  const feed = await (await call("console?after=0", "viewer")).json();
  assert.deepEqual(
    feed.messages.map((m) => m.kind),
    ["command", "msg"],
  );
  assert.equal(feed.messages[1].reply_to, stored.seq);
  const audit = await mf.dispatchFetch(`${base}/audit`, { headers: { Authorization: `Bearer ${access}` } });
  const rows = (await audit.json()).entries.filter((row) => row.what === "command");
  assert.equal(rows.length, 1);
  assert.equal(rows[0].who, "web-console:operator");
  const backup = await mf.dispatchFetch(`${base}/backup/export`, { headers: { Authorization: `Bearer ${access}` } });
  assert.equal(backup.status, 200);
  const snapshot = await backup.json();
  const replacement = await startBroker({ devAuth: false, bindings: { COOR_ADMIN_SECRET: admin } });
  t.after(() => replacement.dispose());
  const destination = await issueToken(replacement, admin, "operator-agent", "admin", {}, { base });
  const restored = await replacement.dispatchFetch(`${base}/backup/restore`, {
    method: "POST",
    headers: {
      Authorization: `Bearer ${destination.token}`,
      "Content-Type": "application/json",
    },
    body: JSON.stringify(snapshot),
  });
  assert.equal(restored.status, 200);
  const reader = await issueToken(replacement, admin, "reader-one", "reader", {}, { base });
  const replayed = await replay(replacement, "", { token: reader.token, base });
  assert.deepEqual(
    replayed.body.messages.map((m) => [m.kind, m.command, m.reply_to]),
    feed.messages.map((m) => [m.kind, m.command, m.reply_to]),
  );
});

test("only full web users, admins and coordinators can send commands", async (t) => {
  const { mf, admin, call, access } = await setup(t);
  assert.equal((await call("messages", "viewer", command())).status, 403);
  for (const role of ["reader", "sender", "worker", "channel-admin", "admin", "coordinator"]) {
    const issued = await issueToken(mf, admin, `${role}-one`, role, {}, { base });
    const response = await send(mf, command(`command-${role}-001`), { token: issued.token, base });
    assert.equal(response.status, ["admin", "coordinator"].includes(role) ? 201 : 403, role);
  }
  const response = await mf.dispatchFetch(`${base}/audit`, { headers: { Authorization: `Bearer ${access}` } });
  const actors = (await response.json()).entries.filter((row) => row.what === "command").map((row) => row.who);
  assert.deepEqual(actors.sort(), ["admin-one", "coordinator-one"]);
});

test("command metadata is bounded and secret checks cover structured arguments", async (t) => {
  for (const patch of [
    { command: undefined },
    { command: null },
    { command: { cmd: "Bad name", args: [] } },
    { command: { cmd: "status", args: [1] } },
    { command: { cmd: "status", args: Array(33).fill("a") } },
    { command: { cmd: "status", args: ["a".repeat(257)] } },
    { command: { cmd: "status", args: ["\ud800"] } },
    { command: { cmd: "status", args: ["\u0000"] } },
    { command: { cmd: "status", args: [], extra: true } },
    { reply_to: 0 },
    { reply_to: 1.5 },
    { reply_to: Number.MAX_SAFE_INTEGER + 1 },
    { kind: "msg" },
    { body: " " },
  ])
    assert.equal(parseSendBody(JSON.stringify({ ...command(), ...patch })).ok, false);
  assert.equal(parseSendBody(JSON.stringify({ ...command(), command: { cmd: "custom", args: [] } })).ok, true);
  const { call, password } = await setup(t);
  const response = await call("messages", "operator", { ...command(), command: { cmd: "custom", args: [password] } });
  assert.equal(response.status, 400);
  const data = await (await call("console?after=0")).json();
  assert.equal(data.messages.length, 0);
});

test("command templates send structured data and replies stay under their command when filtered", async () => {
  let posted;
  const messages = [
    {
      seq: 1,
      kind: "command",
      command: { cmd: "review", args: ["42"] },
      body: "review #42",
      from: "web-console:operator",
      to: "all",
    },
    { seq: 2, kind: "msg", reply_to: 1, body: "Review starts now", from: "worker-one", to: "all" },
    { seq: 3, kind: "msg", body: "Unrelated note", from: "worker-one", to: "all" },
  ];
  const ui = await browser({
    writable: true,
    channels: ["example/repo"],
    snapshot: async (path, options) => {
      if (path.endsWith("/messages")) {
        posted = JSON.parse(options.body);
        return { ok: true, json: async () => ({ seq: 4 }) };
      }
      return { ok: true, json: async () => ({ agents: [], leases: [], messages, last_seq: 3 }) };
    },
  });
  assert.match(ui.html, /Command/);
  ui.el("send-mode").value = "command";
  ui.el("send-mode").onchange();
  assert.deepEqual(
    descendants(ui.el("template"), "option")
      .slice(1)
      .map((n) => n.textContent),
    ["review #<N>", "pause <agent>", "resume <agent>", "status", "metrics <agent>", "update all"],
  );
  ui.el("template").value = "0";
  ui.el("template").onchange();
  ui.el("to").value = "all";
  ui.el("body").value = "review #42";
  ui.el("submit").onclick();
  await ui.settle();
  assert.equal(posted.kind, "command");
  assert.deepEqual(posted.command, { cmd: "review", args: ["42"] });
  // The update order of #274: the text form of the issue gives the typed order.
  ui.el("body").value = "UPDATE all";
  ui.el("submit").onclick();
  await ui.settle();
  assert.equal(posted.kind, "command");
  assert.deepEqual(posted.command, { cmd: "update", args: ["all"] });
  // Issue #364: the host poll of one agent.
  ui.el("body").value = "metrics worker-one";
  ui.el("submit").onclick();
  await ui.settle();
  assert.deepEqual(posted.command, { cmd: "metrics", args: ["worker-one"] });
  ui.el("search").value = "starts now";
  ui.el("search").oninput();
  const cards = ui.el("messages").children;
  assert.equal(cards.length, 1);
  assert.equal(cards[0].dataset.seq, "1");
  assert.match(cards[0].textContent, /review #42.*Review starts now/s);
  const answer = descendants(cards[0], "details").find((n) => n.dataset.seq === "2");
  assert.ok(answer);
  cards[0].open = true;
  answer.open = true;
  ui.el("search").oninput();
  assert.equal(ui.el("messages").children[0].open, true);
  assert.equal(descendants(ui.el("messages"), "details").find((n) => n.dataset.seq === "2").open, true);
});

test("offline agents recover commands through inbox and direct replay", async (t) => {
  const { mf, admin, call } = await setup(t);
  const worker = await issueToken(mf, admin, "offline-agent", "worker", {}, { base });
  const direct = await call("messages", "operator", { ...command("offline-direct-001"), to: "offline-agent" });
  assert.equal(direct.status, 201);
  assert.equal(
    (await call("messages", "operator", { ...command("offline-group-001"), to: "group:review" })).status,
    201,
  );
  assert.equal((await call("messages", "operator", command("offline-fleet-001"))).status, 201);
  const headers = { Authorization: `Bearer ${worker.token}` };
  const page = await replay(mf, "?after=3", { token: worker.token, base });
  assert.equal(page.body.inbox_after, 0);
  const feed = await (await call("console?after=0")).json();
  assert.equal(feed.agents.find((agent) => agent.agent_id === "offline-agent").unread, 2);
  const response = await mf.dispatchFetch(`${base}/inbox?group=review`, { headers });
  assert.equal(response.status, 200);
  const inbox = await response.json();
  assert.deepEqual(
    inbox.messages.map((message) => message.kind),
    ["command", "command", "command"],
  );
  assert.deepEqual(
    inbox.messages.map((message) => message.seq),
    [1, 2, 3],
  );
  const ack = await mf.dispatchFetch(`${base}/inbox`, {
    method: "POST",
    headers: { ...headers, "Content-Type": "application/json" },
    body: JSON.stringify({ through: inbox.through }),
  });
  assert.equal(ack.status, 200);
  const empty = await mf.dispatchFetch(`${base}/inbox?group=review`, { headers });
  assert.equal((await empty.json()).messages.length, 0);
});
