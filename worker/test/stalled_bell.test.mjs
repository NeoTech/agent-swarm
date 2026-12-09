// The stalled bell of the web console (issue #387) from WHATWG DOM APIs; all requests use local stubs. The TUI tests the same rule in cli/src/console/stalled_bell_tests.rs.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser } from "./helpers/web_console_browser.mjs";

const agent = (id, stalled) => ({
  agent_id: id,
  role: "worker",
  streams: 1,
  unread: 0,
  status: { state: "session", stale: false, ...(stalled === undefined ? {} : { stalled }) },
});

// `fleet.now` is the agent list that the next poll returns.
const setup = async (storage = new Map(), first = []) => {
  const fleet = { now: first };
  const ui = await browser({
    channels: ["example/repo"],
    writable: true,
    storage,
    snapshot: async () => ({
      ok: true,
      json: async () => ({ viewer: "web-console-operator", agents: fleet.now, leases: [], messages: [], last_seq: 0 }),
    }),
  });
  const poll = async (agents) => {
    fleet.now = agents;
    ui.intervals.at(-1).fn();
    await ui.settle();
  };
  await ui.settle();
  return { ui, poll };
};

test("a change to stalled rings once; a stay does not ring again", async () => {
  const { ui, poll } = await setup();
  await poll([agent("a1", false), agent("b1", false)]);
  assert.equal(ui.el("bell").textContent, "🔔 0");
  await poll([agent("a1", false), agent("b1", true)]);
  assert.equal(ui.el("bell").textContent, "🔔 1");
  await poll([agent("a1", false), agent("b1", true)]);
  assert.equal(ui.el("bell").textContent, "🔔 1");
  // A click on the toast takes the alert; a stay does not ring again.
  ui.el("toasts").children[0].onclick();
  assert.equal(ui.el("bell").textContent, "🔔 0");
  await poll([agent("a1", false), agent("b1", true)]);
  assert.equal(ui.el("bell").textContent, "🔔 0");
  // It recovers and stalls again: a new change.
  await poll([agent("a1", false), agent("b1", false)]);
  await poll([agent("a1", false), agent("b1", true)]);
  assert.equal(ui.el("bell").textContent, "🔔 1");
});

test("an agent that is stalled at the first snapshot does not ring", async () => {
  const { ui, poll } = await setup(new Map(), [agent("a1", true)]);
  assert.equal(ui.el("bell").textContent, "🔔 0");
  await poll([agent("a1", true)]);
  assert.equal(ui.el("bell").textContent, "🔔 0");
});

test("an older broker that sends no stalled never rings", async () => {
  const { ui, poll } = await setup();
  await poll([agent("a1")]);
  await poll([agent("a1")]);
  assert.equal(ui.el("bell").textContent, "🔔 0");
});

test("a recovered agent loses its alert", async () => {
  const { ui, poll } = await setup();
  await poll([agent("a1", false)]);
  await poll([agent("a1", true)]);
  assert.equal(ui.el("bell").textContent, "🔔 1");
  await poll([agent("a1", false)]);
  assert.equal(ui.el("bell").textContent, "🔔 0");
});

test("the switch turns the alert off and the page keeps the choice", async () => {
  const storage = new Map();
  const { ui, poll } = await setup(storage);
  assert.equal(ui.el("stalled-bell").checked, true, "the default is on");
  ui.el("stalled-bell").checked = false;
  ui.el("stalled-bell").onchange();
  assert.equal(storage.get("coor.console.stalledbell"), "off");
  await poll([agent("a1", false)]);
  await poll([agent("a1", true)]);
  assert.equal(ui.el("bell").textContent, "🔔 0");
  const again = await setup(storage);
  assert.equal(again.ui.el("stalled-bell").checked, false);
});

test("a channel switch does not ring for an agent that is already stalled", async () => {
  const ui = await browser({
    channels: ["example/one", "example/two"],
    writable: true,
    snapshot: async (path) => ({
      ok: true,
      json: async () => ({
        viewer: "web-console-operator",
        agents: path.includes("/example/two/") ? [agent("b1", true)] : [agent("a1", false)],
        leases: [],
        messages: [],
        last_seq: 0,
      }),
    }),
  });
  ui.el("channel").value = "example/one";
  ui.el("load").onclick();
  await ui.settle();
  ui.el("channel").value = "example/two";
  ui.el("load").onclick();
  await ui.settle();
  ui.intervals.at(-1).fn();
  await ui.settle();
  assert.equal(ui.el("bell").textContent, "🔔 0");
});

test("a second stall sends a browser notification again", async () => {
  const notes = [];
  const fleet = { now: [] };
  const ui = await browser({
    channels: ["example/repo"],
    writable: true,
    notification: Object.assign(
      function Notification(title, options) {
        notes.push([title, options.body]);
      },
      { permission: "granted", requestPermission: async () => "granted" },
    ),
    snapshot: async () => ({
      ok: true,
      json: async () => ({ viewer: "web-console-operator", agents: fleet.now, leases: [], messages: [], last_seq: 0 }),
    }),
  });
  await ui.settle();
  ui.el("notifications").onclick();
  await ui.settle();
  const poll = async (agents) => {
    fleet.now = agents;
    ui.intervals.at(-1).fn();
    await ui.settle();
  };
  await poll([agent("a1", false)]);
  await poll([agent("a1", true)]);
  assert.equal(notes.length, 1);
  await poll([agent("a1", false)]);
  await poll([agent("a1", true)]);
  assert.equal(notes.length, 2);
});

test("a second stall sends a browser notification again after a toast click", async () => {
  const notes = [];
  const fleet = { now: [] };
  const ui = await browser({
    channels: ["example/repo"],
    writable: true,
    notification: Object.assign(
      function Notification(title, options) {
        notes.push([title, options.body]);
      },
      { permission: "granted", requestPermission: async () => "granted" },
    ),
    snapshot: async () => ({
      ok: true,
      json: async () => ({ viewer: "web-console-operator", agents: fleet.now, leases: [], messages: [], last_seq: 0 }),
    }),
  });
  await ui.settle();
  ui.el("notifications").onclick();
  await ui.settle();
  const poll = async (agents) => {
    fleet.now = agents;
    ui.intervals.at(-1).fn();
    await ui.settle();
  };
  await poll([agent("a1", false)]);
  await poll([agent("a1", true)]);
  assert.equal(notes.length, 1);
  // The click on the toast takes the alert; it must not keep the announce key.
  ui.el("toasts").children[0].onclick();
  assert.equal(ui.el("bell").textContent, "🔔 0");
  await poll([agent("a1", false)]);
  await poll([agent("a1", true)]);
  assert.equal(ui.el("bell").textContent, "🔔 1");
  assert.equal(notes.length, 2);
});
