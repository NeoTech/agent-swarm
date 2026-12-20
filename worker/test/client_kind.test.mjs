// The client kind of a stream (NeoTech/agent-swarm#463): the edge validation of X-Coor-Client-Kind, presence, the console snapshot and the web Fleet; local Miniflare and WHATWG DOM mocks only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { readFile } from "node:fs/promises";
import { runInNewContext } from "node:vm";
import { test } from "node:test";
import { clientKind, clientKindHeader, denyPolicy, presenceFields, storedClientKind } from "../dist/client_kind.js";
import { BASE, auth, startBroker } from "./support/broker.mjs";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const shared = JSON.parse(await readFile(new URL("../../schema/console-view-cases.json", import.meta.url), "utf8"));

test("the edge reads each valid value and gives null for any other value", () => {
  assert.deepEqual(clientKind("monitor"), { kind: "monitor", tool: null, nudges: null });
  assert.deepEqual(clientKind("agent-run"), { kind: "agent-run", tool: null, nudges: null });
  assert.deepEqual(clientKind("wrap; tool=claude; nudges=on"), { kind: "wrap", tool: "claude", nudges: true });
  assert.deepEqual(clientKind("wrap; tool=none; nudges=off"), { kind: "wrap", tool: null, nudges: false });
  assert.deepEqual(clientKind("wrap; tool=codex-2.1_b; nudges=off"), {
    kind: "wrap",
    tool: "codex-2.1_b",
    nudges: false,
  });
  for (const bad of [
    null,
    undefined,
    "",
    "Monitor",
    "monitor ",
    "wrap",
    "wrap; tool=claude",
    "wrap; tool=claude; nudges=yes",
    "wrap; tool=Claude; nudges=on",
    "wrap; tool=-x; nudges=on",
    "wrap; tool=a b; nudges=on",
    "wrap;tool=claude;nudges=on",
    `wrap; tool=${"x".repeat(33)}; nudges=on`,
    "wrap; tool=claude; nudges=on; direct_from=boss",
    "x".repeat(65),
    "admin",
    // A short GitHub token fits the name form: the token check refuses it.
    "wrap; tool=ghp_abcdefghij0123456789; nudges=on",
  ]) {
    assert.equal(clientKind(bad), null, String(bad));
  }
});

test("a mark keeps one header form and survives the stored state", () => {
  for (const value of ["monitor", "agent-run", "wrap; tool=claude; nudges=on", "wrap; tool=none; nudges=off"]) {
    const mark = clientKind(value);
    assert.equal(clientKindHeader(mark), value);
    assert.deepEqual(storedClientKind(JSON.parse(JSON.stringify(mark))), mark);
  }
  // A changed or old attachment gives no mark.
  for (const stored of [undefined, null, "wrap", { kind: "admin" }, { kind: "wrap", tool: "Bad Name", nudges: true }])
    assert.equal(storedClientKind(stored), null, JSON.stringify(stored));
  assert.deepEqual(presenceFields(null), { client_kind: null, wrap: null });
  assert.deepEqual(presenceFields(clientKind("monitor")), { client_kind: "monitor", wrap: null });
  assert.deepEqual(presenceFields(clientKind("wrap; tool=none; nudges=off")), {
    client_kind: "wrap",
    wrap: { tool: null, nudges: false },
  });
});

test("presence and the console give the kind of each stream; a bad value does not refuse the stream", async (t) => {
  // The read-only web console login of a local test; the password is new for each run.
  const password = randomBytes(32).toString("hex");
  const mf = await startBroker({
    bindings: { COOR_WEB_CONSOLE_VIEW: `viewer:${createHash("sha256").update(password).digest("hex")}` },
  });
  t.after(() => mf.dispose());
  const open = async (agent, kind) => {
    const headers = { ...auth(agent), Upgrade: "websocket", ...(kind === undefined ? {} : { "X-Coor-Client-Kind": kind }) };
    const response = await mf.dispatchFetch(`${BASE}/stream`, { headers });
    assert.equal(response.status, 101, `${agent}: ${kind}`);
    response.webSocket.accept();
    return response.webSocket;
  };
  const sockets = [
    await open("kind-monitor", "monitor"),
    await open("kind-loop", "agent-run"),
    await open("kind-wrap", "wrap; tool=claude; nudges=on"),
    await open("kind-wrap", "monitor"),
    await open("kind-old"),
    await open("kind-bad", "wrap; tool=claude; nudges=on; direct_from=boss"),
  ];
  t.after(() => sockets.forEach((ws) => ws.close()));
  const presence = await (await mf.dispatchFetch(`${BASE}/presence`, { headers: auth("observer") })).json();
  const rows = presence.streams.map((row) => [row.agent_id, row.client_kind, row.wrap]);
  rows.sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b)));
  assert.deepEqual(rows, [
    ["kind-bad", null, null],
    ["kind-loop", "agent-run", null],
    ["kind-monitor", "monitor", null],
    ["kind-old", null, null],
    ["kind-wrap", "monitor", null],
    ["kind-wrap", "wrap", { tool: "claude", nudges: true }],
  ]);
  // The direct_from list of the receiver never leaves its folder.
  assert.ok(!JSON.stringify(presence).includes("direct_from"));

  const login = { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` };
  const board = await (
    await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console?after=0`, { headers: login })
  ).json();
  const clients = Object.fromEntries(board.agents.map((agent) => [agent.agent_id, agent.clients]));
  assert.deepEqual(clients["kind-wrap"], [
    { kind: "monitor", tool: null, nudges: null },
    { kind: "wrap", tool: "claude", nudges: true },
  ]);
  assert.deepEqual(clients["kind-old"], [{ kind: null, tool: null, nudges: null }]);
  assert.deepEqual(clients["kind-loop"], [{ kind: "agent-run", tool: null, nudges: null }]);
});

test("presence gives the deny policy of a wrap stream only (#522)", async (t) => {
  for (const good of ["0123abcd", "none"]) assert.equal(denyPolicy(good), good);
  for (const bad of [null, undefined, "", "0123ABCD", "0123abc", "0123abcde", "none ", "none\n", 12345678])
    assert.equal(denyPolicy(bad), null, String(bad));
  const mf = await startBroker();
  t.after(() => mf.dispose());
  const open = async (agent, kind, deny) => {
    const headers = { ...auth(agent), Upgrade: "websocket", "X-Coor-Client-Kind": kind };
    if (deny !== undefined) headers["X-Coor-Deny-Policy"] = deny;
    const response = await mf.dispatchFetch(`${BASE}/stream`, { headers });
    assert.equal(response.status, 101, `${agent}: ${deny}`);
    response.webSocket.accept();
    return response.webSocket;
  };
  const wrap = "wrap; tool=claude; nudges=on";
  const sockets = [
    await open("deny-set", wrap, "0123abcd"),
    await open("deny-none", wrap, "none"),
    await open("deny-old", wrap),
    await open("deny-bad", wrap, "no rules at all"),
    await open("deny-monitor", "monitor", "0123abcd"),
  ];
  t.after(() => sockets.forEach((ws) => ws.close()));
  const { streams } = await (await mf.dispatchFetch(`${BASE}/presence`, { headers: auth("observer") })).json();
  assert.deepEqual(Object.fromEntries(streams.map((row) => [row.agent_id, row.deny_policy])), {
    "deny-set": "0123abcd",
    "deny-none": "none",
    "deny-old": null,
    "deny-bad": null,
    "deny-monitor": null,
  });
});

test("the web Fleet shows the client kinds of the shared cases of the TUI", async () => {
  for (const [index, entry] of shared.clients.entries()) {
    const agent = { agent_id: `agent-${index}`, role: "worker", last_seen: new Date().toISOString(), clients: entry.clients };
    const ui = await browser({
      channels: ["example/repo"],
      snapshot: async () => ({
        ok: true,
        json: async () => ({ agents: [agent], leases: [], messages: [], last_seq: 0, broker_time: Date.now() }),
      }),
    });
    await ui.settle();
    assert.equal(runInNewContext(`clientsText(${JSON.stringify(agent)})`, ui.context), entry.label, JSON.stringify(entry));
    const row = ui.el("fleet").children[0];
    const tags = descendants(row, "span").filter((span) => span.className === "client-kind");
    if (entry.label === "") assert.equal(tags.length, 0, JSON.stringify(entry));
    else assert.deepEqual(tags.map((tag) => tag.textContent), [entry.label], JSON.stringify(entry));
  }
});
