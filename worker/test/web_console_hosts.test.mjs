// The Hosts box of the web console (NeoTech/agent-swarm#364): fake snapshots only; WHATWG DOM.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser, descendants } from "./helpers/web_console_browser.mjs";
import { descendants as every } from "./support/fake_dom.mjs";

const now = Date.parse("2026-12-06T20:00:00Z");
const MIN = 60_000;
const view = (agent, host, extra = {}) => ({
  agent_id: agent,
  host,
  measured_at: new Date(now).toISOString(),
  load_1m: 1.5,
  cores: 8,
  memory_free_mb: 4096,
  disk_free_mb: 90000,
  builds: 1,
  build_limit: 2,
  runner: "idle",
  usage: { tool: "claude", percent: 40, resets_at: null, measured_at: new Date(now).toISOString() },
  capacity: "full",
  endpoint: null,
  reply_to: null,
  at: new Date(now).toISOString(),
  age_ms: MIN,
  stale: false,
  flags: [],
  ...extra,
});
const base = {
  viewer: "operator",
  broker_time: now,
  agents: [
    { agent_id: "worker-one", role: "worker", last_seen: new Date(now).toISOString() },
    { agent_id: "worker-two", role: "worker", last_seen: new Date(now).toISOString() },
  ],
  leases: [],
  messages: [],
  last_seq: 0,
};
const open = (snapshot) =>
  browser({ channels: ["neotech/camcraft"], saved: "neotech/camcraft", now, snapshot: async () => ({ ok: true, json: async () => snapshot }) });

test("the Hosts box is hidden without snapshots (an older broker sends none)", async () => {
  const ui = await open(base);
  assert.equal(ui.el("section-hosts").hidden, true);
  assert.equal(ui.el("hosts-list").children.length, 0);
});

test("agents are grouped by host label with flags, a stale mark and small charts", async () => {
  const hosts = [
    { host: "lab-1", agents: [view("worker-one", "lab-1", { flags: ["overloaded", "usage-near-limit"], load_1m: 20 })] },
    {
      host: "lab-2",
      agents: [view("worker-two", "lab-2", { stale: true, age_ms: 40 * MIN, flags: ["stale"] })],
    },
  ];
  const host_history = {
    "worker-one": [
      { at: new Date(now - 10 * MIN).toISOString(), load_1m: 4, memory_free_mb: 5000, usage_percent: 30 },
      { at: new Date(now).toISOString(), load_1m: 20, memory_free_mb: 3000, usage_percent: 90 },
    ],
  };
  const ui = await open({ ...base, hosts, host_history });
  assert.equal(ui.el("section-hosts").hidden, false);
  assert.equal(ui.el("hosts-heading").textContent, "Hosts (2)");
  const groups = ui.el("hosts-list").children;
  assert.deepEqual(groups.map((group) => group.dataset.host), ["lab-1", "lab-2"]);
  assert.equal(groups[0].children[0].textContent, "Host lab-1 (overloaded)");
  assert.equal(groups[1].children[0].textContent, "Host lab-2 (stale)");
  const one = groups[0].children[1];
  assert.match(one.textContent, /load 20\/8 · mem 4096 MB · disk 90000 MB · builds 1\/2 · runner idle · usage claude 40% · capacity full · 1 min ago/);
  const flags = descendants(one, "span").filter((span) => span.className.startsWith("host-flag"));
  assert.deepEqual(flags.map((flag) => flag.textContent), ["overloaded", "usage-near-limit"]);
  // The stale agent says so in text, not by color alone.
  const two = groups[1].children[1];
  assert.equal(two.className, "host-agent host-stale");
  assert.ok(descendants(two, "span").some((span) => span.textContent === "stale"));
  assert.match(two.textContent, /40 min ago/);
  // Three charts for the agent with history; each names its values for hover and screen readers.
  const svgs = every(one).filter((node) => node.tagName === "SVG");
  assert.equal(svgs.length, 3);
  assert.equal(svgs[0].getAttribute("aria-label"), "load: now 20, low 4, high 20 (2 snapshots)");
  assert.equal(svgs[2].getAttribute("aria-label"), "usage: now 90%, low 30%, high 90% (2 snapshots)");
  const line = every(svgs[2]).find((node) => node.tagName === "POLYLINE");
  assert.equal(line.getAttribute("points"), "0.0,16.0 96.0,4.0");
  // No history: no chart, a dash.
  assert.equal(every(two).filter((node) => node.tagName === "SVG").length, 0);
});

// Issue #374: the highest window and its name in the row; each window, with na and -, in the detail line.
test("the row shows the highest window; the detail line keeps na apart from - and local from -", async () => {
  const at = new Date(now).toISOString();
  const win = (window, percent, model = null) => ({ window, model, percent, resets_at: null, measured_at: at });
  const hosts = [
    {
      host: "lab-1",
      agents: [
        view("worker-one", "lab-1", { windows: [win("session_5h", 43), win("week", 99), win("week_model", 34, "fable")] }),
        view("worker-two", "lab-1", { usage: null, windows: [win("week", null)] }),
        view("worker-three", "lab-1", { usage: null, windows: [] }),
        view("worker-four", "lab-1", { usage: null, windows: null }),
      ],
    },
  ];
  const ui = await open({ ...base, hosts, host_history: null });
  const rows = ui.el("hosts-list").children[0].children.slice(1);
  assert.match(rows[0].textContent, /usage wk 99% · capacity/);
  assert.match(rows[0].textContent, /usage windows: 5h 43%, wk 99%, wk fable 34%/);
  assert.match(rows[1].textContent, /usage - · capacity/);
  assert.match(rows[1].textContent, /usage windows: 5h na, wk -, wk model na/);
  assert.match(rows[2].textContent, /usage local · capacity/);
  assert.doesNotMatch(rows[2].textContent, /usage windows/);
  assert.match(rows[3].textContent, /usage - · capacity/);
  assert.doesNotMatch(rows[3].textContent, /usage windows/);
  // An older broker sends no windows: the single value shows as before.
  const old = view("worker-one", "lab-1");
  delete old.windows;
  const older = await open({ ...base, hosts: [{ host: "lab-1", agents: [old] }], host_history: null });
  assert.match(older.el("hosts-list").children[0].children[1].textContent, /usage claude 40% · capacity/);
});

test("a bad view from the broker is dropped, not drawn", async () => {
  const hosts = [{ host: "lab-1", agents: [{ agent_id: "worker-one", host: "lab-1" }, view("worker-two", "lab-1")] }];
  const ui = await open({ ...base, hosts, host_history: null });
  const rows = ui.el("hosts-list").children[0].children.slice(1);
  assert.deepEqual(rows.map((row) => row.dataset.agent), ["worker-two"]);
});
