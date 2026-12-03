// Web console "No owner" chip of issue #273, from WHATWG DOM semantics; all requests use local stubs.
import assert from "node:assert/strict";
import { runInNewContext } from "node:vm";
import { test } from "node:test";
import { browser } from "./helpers/web_console_browser.mjs";

const now = Date.parse("2026-12-03T12:00:00Z");
const agent = (agent_id, extra = {}) => ({
  agent_id,
  role: "worker",
  last_seen: new Date(now - 60_000).toISOString(),
  live_state: "live",
  ...extra,
});
const fleet = () => [
  agent("zed-1", { owner: "zed" }),
  agent("amy-1", { owner: "amy" }),
  agent("second-session"),
  agent("worker-2", { owner: "" }),
];
const setup = async (agents) => {
  const data = { agents, leases: [], messages: [], last_seq: 0, broker_time: now };
  const ui = await browser({
    now,
    writable: true,
    channels: ["example/repo"],
    snapshot: async () => ({ ok: true, json: async () => structuredClone(data) }),
  });
  await ui.settle();
  const refresh = () => runInNewContext("refresh()", ui.context);
  return { ui, data, refresh };
};
const chips = (ui) => ui.el("owner-filters").children.map((chip) => chip.textContent);
const chip = (ui, label) => ui.el("owner-filters").children.find((item) => item.textContent === label);
const pressed = (ui) =>
  ui
    .el("owner-filters")
    .children.filter((item) => item.getAttribute("aria-pressed") === "true")
    .map((item) => item.textContent);
const names = (ui) =>
  ui
    .el("fleet")
    .children.map((row) => row.title)
    .sort();

test("the No owner chip comes last and selects only the agents without an owner", async () => {
  const { ui } = await setup(fleet());
  assert.deepEqual(chips(ui), ["All owners", "amy", "zed", "No owner"]);
  assert.deepEqual(pressed(ui), ["All owners"]);

  chip(ui, "No owner").onclick();
  assert.deepEqual(names(ui), ["second-session", "worker-2"]);
  assert.deepEqual(pressed(ui), ["No owner"]);
  assert.equal(ui.el("fleet-heading").textContent, "Fleet (2 of 4)");
  assert.match(ui.el("filter-summary").textContent, /owner: No owner/);

  chip(ui, "amy").onclick();
  assert.deepEqual(names(ui), ["amy-1"]);
  assert.deepEqual(pressed(ui), ["amy"]);

  chip(ui, "No owner").onclick();
  ui.el("clear-filters").onclick();
  assert.deepEqual(names(ui), ["amy-1", "second-session", "worker-2", "zed-1"]);
  assert.deepEqual(pressed(ui), ["All owners"]);
  assert.match(ui.el("filter-summary").textContent, /owner: all/);
});

test("a fleet where each agent has an owner has no No owner chip", async () => {
  const { ui } = await setup([agent("amy-1", { owner: "amy" })]);
  assert.deepEqual(chips(ui), ["All owners", "amy"]);
});

test("a selected No owner chip stays after the last agent without an owner leaves", async () => {
  const { ui, data, refresh } = await setup(fleet());
  chip(ui, "No owner").onclick();
  data.agents = [agent("amy-1", { owner: "amy" })];
  await refresh();
  assert.deepEqual(chips(ui), ["All owners", "amy", "No owner"]);
  assert.deepEqual(names(ui), []);
  chip(ui, "All owners").onclick();
  assert.deepEqual(chips(ui), ["All owners", "amy"]);
});

test("retired and gone agents without an owner give no chip until they are shown", async () => {
  const { ui } = await setup([
    agent("amy-1", { owner: "amy" }),
    agent("old", { token_state: "ended", live_state: "gone" }),
    agent("away", { live_state: "gone" }),
  ]);
  assert.deepEqual(chips(ui), ["All owners", "amy"]);
  for (const toggle of ["retired", "gone"]) {
    ui.el(toggle).onclick();
    assert.deepEqual(chips(ui), ["All owners", "amy", "No owner"], toggle);
    ui.el(toggle).onclick();
    assert.deepEqual(chips(ui), ["All owners", "amy"], toggle);
  }
});

test("an owner with the name of the chip does not mix with the agents without an owner", async () => {
  const { ui } = await setup([agent("named", { owner: "No owner" }), agent("bare")]);
  const [, named, bare] = ui.el("owner-filters").children;
  named.onclick();
  assert.deepEqual(names(ui), ["named"]);
  ui.el("owner-filters").children[2].onclick();
  assert.deepEqual(names(ui), ["bare"]);
  assert.equal(bare.textContent, "No owner");
});
