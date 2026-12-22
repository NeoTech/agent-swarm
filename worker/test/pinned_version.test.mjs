// The version pin of a stream (NeoTech/agent-swarm#532): presence, the console snapshot and the web Fleet; local Miniflare and WHATWG DOM mocks only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, auth, startBroker } from "./support/broker.mjs";
import { browser } from "./helpers/web_console_browser.mjs";

test("presence and the console give the pin of each agent; a bad value does not refuse the stream", async (t) => {
  const password = randomBytes(32).toString("hex");
  const mf = await startBroker({
    bindings: { COOR_WEB_CONSOLE_VIEW: `viewer:${createHash("sha256").update(password).digest("hex")}` },
  });
  t.after(() => mf.dispose());
  const open = async (agent, pin) => {
    const headers = { ...auth(agent), Upgrade: "websocket", ...(pin === undefined ? {} : { "X-Coor-Pinned-Version": pin }) };
    const response = await mf.dispatchFetch(`${BASE}/stream`, { headers });
    assert.equal(response.status, 101, `${agent}: ${pin}`);
    response.webSocket.accept();
    return response.webSocket;
  };
  const sockets = [await open("pin-set", "0.1.18"), await open("pin-none"), await open("pin-bad", "latest")];
  t.after(() => sockets.forEach((ws) => ws.close()));
  const want = { "pin-set": "0.1.18", "pin-none": null, "pin-bad": null };
  const { streams } = await (await mf.dispatchFetch(`${BASE}/presence`, { headers: auth("observer") })).json();
  assert.deepEqual(Object.fromEntries(streams.map((row) => [row.agent_id, row.pinned_version])), want);
  const login = { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` };
  const board = await (
    await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console?after=0`, { headers: login })
  ).json();
  const pins = Object.fromEntries(board.agents.map((agent) => [agent.agent_id, agent.pinned_version]));
  for (const [agent, pin] of Object.entries(want)) assert.equal(pins[agent], pin, agent);
});

test("the web Fleet shows which agents a pin holds back", async () => {
  const rows = [
    ["0.1.18", "0.1.18", "update: v0.1.18 → v0.1.19 (pinned at v0.1.18)"],
    // The pin lets the update through: the normal mark.
    ["0.1.18", "0.1.19", "update: v0.1.18 → v0.1.19"],
    ["0.1.18", null, "update: v0.1.18 → v0.1.19"],
    ["0.1.19", "0.1.19", ""],
  ];
  const ui = await browser({
    channels: ["example/repo"],
    snapshot: async () => ({
      ok: true,
      json: async () => ({
        agents: rows.map(([client_version, pinned_version], i) => ({
          agent_id: `agent-${i}`,
          role: "worker",
          client_version,
          pinned_version,
        })),
        leases: [],
        messages: [],
        last_seq: 0,
        broker: { version: "0.1.19", latest_release: "0.1.19" },
      }),
    }),
  });
  for (const [index, [, , label]] of rows.entries())
    assert.equal(ui.el("fleet").children[index].children.at(-1).textContent, label, String(index));
  const title = (index) => ui.el("fleet").children[index].children.at(-1).children[0].title;
  assert.match(title(0), /Raise pinned_version/);
  assert.match(title(1), /coor self-update/);
});
