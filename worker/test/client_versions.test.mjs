// Client version reporting from issue #132; local Miniflare and WHATWG DOM mocks only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, auth, startBroker } from "./support/broker.mjs";
import { browser } from "./helpers/web_console_browser.mjs";

test("authenticated HTTP and stream requests update the reported version", async (t) => {
  const password = randomBytes(32).toString("base64url");
  const mf = await startBroker({
    bindings: { COOR_WEB_CONSOLE_VIEW: "viewer:" + createHash("sha256").update(password).digest("hex") },
  });
  t.after(() => mf.dispose());
  const headers = { ...auth("version-worker"), "User-Agent": "coor/0.1.0" };
  assert.equal((await mf.dispatchFetch(`${BASE}/identity`, { headers })).status, 200);
  const fleet = async () => {
    const response = await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console`, {
      headers: { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` },
    });
    assert.equal(response.status, 200);
    return response.json();
  };
  assert.equal((await fleet()).agents.find((a) => a.agent_id === "version-worker").client_version, "0.1.0");
  const response = await mf.dispatchFetch(`${BASE}/stream`, { headers: { ...headers, Upgrade: "websocket" } });
  assert.equal(response.status, 101);
  response.webSocket.accept();
  headers["User-Agent"] = "coor/0.1.2-dev.3+abcdef0";
  await mf.dispatchFetch(`${BASE}/health`, { headers });
  const presence = await (await mf.dispatchFetch(`${BASE}/presence`, { headers: auth("observer") })).json();
  assert.equal(presence.streams[0].client_version, "0.1.2-dev.3+abcdef0");
  assert.equal(
    (await fleet()).agents.find((a) => a.agent_id === "version-worker").client_version,
    "0.1.2-dev.3+abcdef0",
  );
  delete headers["User-Agent"];
  await mf.dispatchFetch(`${BASE}/identity`, { headers });
  assert.equal((await fleet()).agents.find((a) => a.agent_id === "version-worker").client_version, null);
  response.webSocket.close();
});

test("viewer fleet displays versions and filters outdated clients", async () => {
  const versions = ["0.1.1", "0.1.2", "0.0.9", "0.1.3-dev.1+abcdef0", null, "0.1.10"];
  const ui = await browser({
    channels: ["example/repo"],
    snapshot: async () => ({
      ok: true,
      json: async () => ({
        agents: versions.map((client_version, i) => ({ agent_id: `agent-${i}`, role: "worker", client_version })),
        leases: [],
        messages: [],
        last_seq: 0,
        broker: { version: "0.1.2", latest_release: "0.1.2" },
      }),
    }),
  });
  const rows = ui.el("fleet").children;
  assert.equal(rows[0].children[4].getAttribute("data-label"), "Version");
  assert.match(rows[0].children[4].textContent, /update: v0.1.1 → v0.1.2/);
  assert.equal(rows[0].children[4].children[0].title, "Run `coor self-update` on that machine.");
  assert.match(rows[0].children[4].children[0].className, /version-amber/);
  assert.match(rows[2].children[4].children[0].className, /version-red/);
  assert.equal(rows[3].children[4].textContent, "dev");
  assert.equal(rows[4].children[4].textContent, "unknown");
  assert.equal(rows[5].children[4].textContent, "v0.1.10");
  ui.el("outdated").onclick();
  assert.equal(ui.el("fleet").children.length, 2);
  ui.el("clear-filters").onclick();
  assert.equal(ui.el("fleet").children.length, 6);
});

test("build metadata does not change release order and dev targets give no warnings", async () => {
  for (const [target, version, expected] of [
    ["0.1.2", "0.1.2+build-1", false],
    ["0.1.2+build-1", "0.1.1", true],
    ["0.1.2+build-1", "0.1.2-rc.1", true],
    ["0.1.2-dev.1+abcdef0", "0.1.1", false],
    ["0.1.10", "0.1.9", true],
    ["1.0.0", "2.0.0", false],
  ]) {
    const ui = await browser({
      channels: ["example/repo"],
      snapshot: async () => ({
        ok: true,
        json: async () => ({
          agents: [{ agent_id: "agent", role: "worker", client_version: version }],
          leases: [],
          messages: [],
          last_seq: 0,
          broker: { latest_release: target },
        }),
      }),
    });
    assert.equal(ui.el("fleet").textContent.includes("update:"), expected, `${version} vs ${target}`);
  }
});
