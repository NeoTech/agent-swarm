// Web console Audit view (NeoTech/agent-swarm#155) in the local browser stand-in: no credentials and no network.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const entries = [
  {
    who: "admin secret",
    what: "token_revoke",
    target: "token 0123456789abcdef: 1 revoked",
    why: "session ended",
    when: "2026-12-01T10:00:00.000Z",
  },
  {
    who: "m5-coord (token 1111111111111111)",
    what: "forced_release",
    target: "lease issue:7",
    why: "",
    when: "2026-11-30T09:00:00.000Z",
  },
];
const snapshot = async (path) => {
  if (path.includes("/audit")) return { ok: true, json: async () => ({ entries }) };
  return { ok: true, json: async () => ({ agents: [], leases: [], messages: [], last_seq: 0, broker_time: 0 }) };
};

test("only a full-details session has the Audit view", async () => {
  const view = await browser({ channels: ["example/repo"], snapshot });
  assert.doesNotMatch(view.html, /section-audit|audit-load/);
  const full = await browser({ writable: true, channels: ["example/repo"], snapshot });
  assert.match(full.html, /<details id="section-audit"/);
  assert.match(full.html, /<option value="token_revoke">token_revoke<\/option>/);
  assert.match(full.html, /href="#section-audit"/);
});

test("the Audit view sends the filters and shows each line as text", async () => {
  const ui = await browser({ writable: true, channels: ["example/repo"], snapshot });
  ui.el("audit-since").value = "7d";
  ui.el("audit-agent").value = " m5-coord ";
  ui.el("audit-op").value = "";
  ui.el("audit-load").onclick();
  await ui.settle();
  await ui.settle();
  assert.equal(ui.requests.at(-1).path, "/v1/channels/example/repo/audit?since=7d&agent=m5-coord");
  const rows = descendants(ui.el("audit-rows"), "tr");
  assert.equal(rows.length, 2);
  assert.deepEqual(
    descendants(rows[0], "td").map((cell) => cell.textContent),
    ["2026-12-01T10:00:00.000Z", "token_revoke", "admin secret", "token 0123456789abcdef: 1 revoked", "session ended"],
  );
  assert.equal(ui.el("audit-heading").textContent, "Audit (2)");
  assert.equal(ui.el("audit-load").disabled, false);
});

test("the Audit view says why a read failed and clears on a channel change", async () => {
  let refuse = false;
  const ui = await browser({
    writable: true,
    channels: ["example/repo"],
    snapshot: async (path, options) =>
      refuse && path.includes("/audit") ? { ok: false, status: 400, json: async () => ({}) } : snapshot(path, options),
  });
  ui.el("audit-load").onclick();
  await ui.settle();
  await ui.settle();
  assert.equal(descendants(ui.el("audit-rows"), "tr").length, 2);
  refuse = true;
  ui.el("audit-since").value = "yesterday";
  ui.el("audit-load").onclick();
  await ui.settle();
  await ui.settle();
  assert.match(ui.el("audit-status").textContent, /Audit failed: Request refused: HTTP 400/);
  ui.el("channel").value = "";
  ui.el("other").value = "example/other";
  ui.el("load").onclick();
  assert.equal(ui.el("audit-rows").children.length, 0);
  assert.equal(ui.el("audit-heading").textContent, "Audit");
});
