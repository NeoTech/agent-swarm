// Web console live-state filter of issue #238, from WHATWG DOM and Web Storage APIs; all requests use local stubs.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { runInNewContext } from "node:vm";
import { test } from "node:test";
import { browser } from "./helpers/web_console_browser.mjs";

const now = Date.parse("2026-12-02T12:00:00Z");
const seen = (minutes) => new Date(now - minutes * 60_000).toISOString();
const fleet = () => ({
  agents: [
    { agent_id: "live-one", role: "worker", owner: "Active", last_seen: seen(1), live_state: "live", streams: 1 },
    { agent_id: "idle-one", role: "worker", last_seen: seen(2), live_state: "idle", streams: 1 },
    { agent_id: "gone-one", role: "worker", owner: "Stale", last_seen: seen(600), live_state: "gone", streams: 0 },
    // A gone agent that holds a live lease stays in the list: it blocks the issue.
    { agent_id: "gone-holder", role: "worker", last_seen: seen(700), live_state: "gone", streams: 0 },
    // An older broker sends no live_state; connected false means gone.
    { agent_id: "legacy-closed", role: "worker", last_seen: seen(800), connected: false, streams: 0 },
    // No field at all: unknown, so the agent is not hidden.
    { agent_id: "unknown", role: "worker", last_seen: seen(900) },
    { agent_id: "gh-7", role: "worker", last_seen: seen(3), live_state: "live", streams: 2 },
  ],
  leases: [{ key: "issue:9", kind: "work", holder: "gone-holder", taken_ms: now - 60_000, expires_ms: now + 600_000 }],
  messages: [],
  last_seq: 0,
  broker_time: now,
});
const setup = async (options = {}) => {
  const ui = await browser({
    now,
    writable: true,
    channels: ["example/repo"],
    snapshot: async () => ({ ok: true, json: async () => fleet() }),
    ...options,
  });
  await ui.settle();
  return ui;
};
const names = (ui) =>
  ui
    .el("fleet")
    .children.map((row) => row.title)
    .sort();
const recipients = (ui) => ui.el("to-list").children.map((option) => option.dataset.value);
const owners = (ui) => ui.el("owner-filter").children.map((option) => option.textContent);

test("gone agents are hidden by default with a count, and the Gone chip shows them", async () => {
  const ui = await setup();
  assert.deepEqual(names(ui), ["gh-7", "gone-holder", "idle-one", "live-one", "unknown"]);
  assert.equal(ui.el("fleet-heading").textContent, "Fleet (5)");
  assert.equal(ui.el("gone").textContent, "Gone (2)");
  assert.equal(ui.el("gone").getAttribute("aria-pressed"), "false");
  // The To list and the owner chips use the same rule.
  assert.ok(!recipients(ui).includes("gone-one"));
  assert.ok(!recipients(ui).includes("legacy-closed"));
  assert.ok(recipients(ui).includes("gone-holder"));
  assert.deepEqual(owners(ui), ["All owners", "Active", "No owner"]);

  ui.el("gone").onclick();
  assert.equal(ui.el("gone").getAttribute("aria-pressed"), "true");
  assert.deepEqual(names(ui), ["gh-7", "gone-holder", "gone-one", "idle-one", "legacy-closed", "live-one", "unknown"]);
  assert.ok(recipients(ui).includes("gone-one"));
  assert.deepEqual(owners(ui), ["All owners", "Active", "Stale", "No owner"]);
  assert.equal(JSON.parse(ui.storage.get("coor.console.view")).gone, true);

  ui.el("clear-filters").onclick();
  assert.equal(ui.el("gone").getAttribute("aria-pressed"), "false");
  assert.deepEqual(names(ui), ["gh-7", "gone-holder", "idle-one", "live-one", "unknown"]);
});

test("a saved Gone choice is restored, and a row shows its state and a shared name", async () => {
  const ui = await setup({ savedView: { gone: true } });
  assert.equal(names(ui).length, 7);
  const row = (id) => ui.el("fleet").children.find((item) => item.title === id);
  const textOf = (node) => node.children.map((cell) => cell.textContent).join(" ");
  assert.match(textOf(row("idle-one")), /\bidle\b/);
  assert.match(textOf(row("gone-one")), /\bgone\b/);
  assert.match(textOf(row("gh-7")), /2 sessions use this name/);
  assert.doesNotMatch(textOf(row("live-one")), /sessions use this name/);
  ui.el("gone").onclick();
  assert.ok(!names(ui).includes("gone-one"));
});

test("a worker that stops leaves the list on the next snapshot", async () => {
  let data = fleet();
  const ui = await setup({ snapshot: async () => ({ ok: true, json: async () => data }) });
  assert.ok(names(ui).includes("live-one"));
  data = fleet();
  Object.assign(data.agents[0], { live_state: "gone", streams: 0 });
  await runInNewContext("refresh()", ui.context);
  assert.ok(!names(ui).includes("live-one"));
  assert.equal(ui.el("gone").textContent, "Gone (3)");
});

// The TUI tests the same cases (cli/src/console/live.rs): one fleet list rule for both consoles.
const shared = JSON.parse(await readFile(new URL("../../schema/fleet-list-cases.json", import.meta.url), "utf8"));
test("every filter combination agrees with the shared cases of the TUI", async () => {
  assert.equal(shared.cases.length, 16);
  const ids = new Set(shared.agents.map((agent) => agent.agent_id));
  for (const { retired, gone, services, role, fleet: want, to, gone_count } of shared.cases) {
    const data = {
      agents: shared.agents,
      leases: shared.leases,
      broker_time: shared.broker_time,
      messages: [],
      last_seq: 0,
    };
    const ui = await setup({
      savedView: { retired, gone, services, role },
      snapshot: async () => ({ ok: true, json: async () => structuredClone(data) }),
    });
    const label = JSON.stringify({ retired, gone, services, role });
    assert.deepEqual(names(ui), want, "fleet of " + label);
    assert.deepEqual(
      recipients(ui)
        .filter((id) => ids.has(id))
        .sort(),
      to,
      "To of " + label,
    );
    assert.equal(ui.el("gone").textContent, `Gone (${gone_count})`, label);
  }
});

test("the Retired chip alone shows a retired agent of each broker and leaves the Gone count", async () => {
  const data = fleet();
  data.agents.push(
    { agent_id: "retired-now", role: "worker", live_state: "gone", streams: 0, token_state: "ended" },
    { agent_id: "retired-old", role: "worker", connected: false, token_state: "ended" },
  );
  const ui = await setup({ snapshot: async () => ({ ok: true, json: async () => data }) });
  assert.ok(!names(ui).includes("retired-now"));
  assert.equal(ui.el("gone").textContent, "Gone (2)");
  ui.el("retired").onclick();
  assert.ok(names(ui).includes("retired-now") && names(ui).includes("retired-old"));
  assert.ok(recipients(ui).includes("retired-now"));
  assert.ok(!names(ui).includes("gone-one"));
  assert.equal(ui.el("gone").textContent, "Gone (2)");
});

test("a chosen recipient that turns gone stays chosen after a refresh", async () => {
  let data = fleet();
  const ui = await setup({ snapshot: async () => ({ ok: true, json: async () => data }) });
  ui.el("to").value = "live-one";
  data = fleet();
  Object.assign(data.agents[0], { live_state: "gone", streams: 0 });
  await runInNewContext("refresh()", ui.context);
  assert.equal(ui.el("to").value, "live-one");
  // An agent that the snapshot no longer lists is not kept.
  data = fleet();
  data.agents.shift();
  await runInNewContext("refresh()", ui.context);
  assert.equal(ui.el("to").value, "");
});

// Issue #295: the #238 rule keeps only a recipient that the text selected; a typed hidden id is not a recipient.
test("a typed id of a hidden gone agent does not become a recipient after a refresh", async () => {
  const ui = await setup();
  ui.el("body").value = "Hello";
  ui.el("to").value = "gone-one";
  ui.el("to").oninput();
  await runInNewContext("refresh()", ui.context);
  await runInNewContext("refresh()", ui.context);
  assert.ok(!recipients(ui).includes("gone-one"));
  assert.equal(ui.el("to").value, "gone-one");
  assert.equal(ui.el("submit").disabled, true);
});

test("a recipient chosen by its display name stays chosen when it turns gone", async () => {
  const named = () => {
    const data = fleet();
    data.agents[0].display_name = "Alice";
    return data;
  };
  let data = named();
  const ui = await setup({ snapshot: async () => ({ ok: true, json: async () => data }) });
  ui.el("body").value = "Hello";
  ui.el("to").value = "alice";
  ui.el("to").oninput();
  assert.equal(ui.el("submit").disabled, false);
  data = named();
  Object.assign(data.agents[0], { live_state: "gone", streams: 0 });
  await runInNewContext("refresh()", ui.context);
  assert.ok(recipients(ui).includes("live-one"));
  assert.equal(ui.el("to").value, "alice");
  assert.equal(ui.el("submit").disabled, false);
});
