// The Hosts section of the web console (NeoTech/agent-swarm#364, #438): fake snapshots only; WHATWG DOM.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser, descendants } from "./helpers/web_console_browser.mjs";
import { descendants as every } from "./support/fake_dom.mjs";

const now = Date.parse("2026-12-06T20:00:00Z");
const MIN = 60_000;
const at = new Date(now).toISOString();
const view = (agent, host, extra = {}) => ({
  agent_id: agent,
  host,
  measured_at: at,
  load_1m: 1.5,
  cores: 8,
  memory_free_mb: 4096,
  disk_free_mb: 90000,
  builds: 1,
  build_limit: 2,
  runner: "idle",
  usage: { tool: "claude", percent: 40, resets_at: null, measured_at: at },
  capacity: "full",
  endpoint: null,
  reply_to: null,
  at,
  age_ms: MIN,
  stale: false,
  flags: [],
  ...extra,
});
const base = {
  viewer: "operator",
  broker_time: now,
  agents: [
    { agent_id: "worker-one", role: "worker", last_seen: at },
    { agent_id: "worker-two", role: "worker", last_seen: at },
  ],
  leases: [],
  messages: [],
  last_seq: 0,
};
const open = (snapshot, extra = {}) =>
  browser({
    channels: ["neotech/camcraft"],
    saved: "neotech/camcraft",
    now,
    snapshot: async () => ({ ok: true, json: async () => (typeof snapshot === "function" ? snapshot() : snapshot) }),
    ...extra,
  });
const cards = (ui) => ui.el("hosts-list").children;
const part = (card, name) => descendants(card.children[0], "span").find((node) => node.className === name)?.textContent;
const flags = (node) =>
  descendants(node, "span")
    .filter((span) => span.className.startsWith("host-flag"))
    .map((flag) => flag.textContent);
const rows = (card) => card.children.filter((node) => node.className.startsWith("host-agent"));
const svgs = (node) => every(node).filter((item) => item.tagName === "SVG");

test("the Hosts section is hidden without snapshots (an older broker sends none)", async () => {
  const ui = await open(base);
  assert.equal(ui.el("section-hosts").hidden, true);
  assert.equal(cards(ui).length, 0);
});

test("a machine has one card: its agents on one line, its values one time, its charts only in the open card", async () => {
  const hosts = [
    {
      host: "lab-1",
      agents: [
        view("worker-one", "lab-1", { age_ms: 4 * MIN, load_1m: 9, memory_free_mb: 1000, usage: null }),
        view("worker-two", "lab-1", { flags: ["overloaded", "usage-near-limit"], load_1m: 20, disk_free_mb: 3308870 }),
        view("worker-old", "lab-1", { age_ms: 40 * MIN, stale: true, flags: ["stale", "low-disk"] }),
      ],
    },
  ];
  const host_history = {
    "worker-one": [{ at, load_1m: 7, memory_free_mb: 1000, usage_percent: null }],
    "worker-two": [
      { at: new Date(now - 10 * MIN).toISOString(), load_1m: 4, memory_free_mb: 5000, usage_percent: 30 },
      { at, load_1m: 20, memory_free_mb: 3000, usage_percent: 90 },
    ],
  };
  const ui = await open({ ...base, hosts, host_history });
  assert.equal(ui.el("section-hosts").hidden, false);
  assert.equal(cards(ui).length, 1);
  const [card] = cards(ui);
  assert.equal(card.dataset.host, "lab-1");
  assert.equal(card.tagName, "DETAILS");
  assert.equal(card.open, false, "a card starts closed");
  // Review of #443: the agents are in name order, not in the age order of the broker.
  assert.equal(part(card, "host-names"), "worker-old (stale), worker-one, worker-two");
  // The values of the newest snapshot, one time; an old snapshot of another agent does not change them or the flags.
  assert.equal(part(card, "host-facts"), "load 20/8 · 4.1 GB memory free · 3.3 TB disk free · builds 1/2 · runner idle");
  assert.deepEqual(flags(card.children[0]), ["overloaded", "usage-near-limit"]);
  assert.equal(svgs(card.children[0]).length, 0, "the closed card has no chart");
  // Load and memory of the machine, then the usage of each agent with a reading.
  assert.deepEqual(
    svgs(card).map((svg) => svg.getAttribute("aria-label")),
    [
      "load: now 20, low 4, high 20 (2 snapshots)",
      "free memory: now 3 GB, low 3 GB, high 5 GB (2 snapshots)",
      "usage: now 90%, low 30%, high 90% (2 snapshots)",
    ],
  );
  const line = every(svgs(card)[2]).find((node) => node.tagName === "POLYLINE");
  assert.equal(line.getAttribute("points"), "0.0,16.0 96.0,4.0");
  assert.deepEqual(
    rows(card).map((row) => row.children.slice(0, 2).map((node) => node.textContent).join("")),
    [
      "worker-old · usage claude 40% · capacity full · 40 min ago",
      "worker-one · capacity full · 4 min ago",
      "worker-two · usage claude 40% · capacity full · 1 min ago",
    ],
  );
  // The stale agent says so in text, not by color alone.
  assert.equal(rows(card)[0].className, "host-agent host-stale");
  assert.deepEqual(flags(rows(card)[0]), ["stale"]);
});

// Review of #443: the broker sends the agents of a group newest first, so the order changes with each heartbeat.
test("the agents of a card keep their name order when the newest snapshot changes", async () => {
  let newest = "worker-two";
  const ui = await open(() => {
    const ids = newest === "worker-two" ? ["worker-two", "worker-one"] : ["worker-one", "worker-two"];
    return { ...base, hosts: [{ host: "lab-1", agents: ids.map((id) => view(id, "lab-1")) }] };
  });
  assert.equal(part(cards(ui)[0], "host-names"), "worker-one, worker-two");
  const before = cards(ui)[0];
  newest = "worker-one";
  ui.intervals.find((timer) => timer.ms === 5000).fn();
  await ui.settle();
  assert.equal(part(cards(ui)[0], "host-names"), "worker-one, worker-two");
  assert.equal(cards(ui)[0], before, "the same names and ages draw nothing again");
});

// Review of #443: a card is a control that takes the focus; a redraw gives the focus back to the same machine.
test("a redraw of the Hosts list keeps the focus on the card of the same machine", async () => {
  let age = MIN;
  const ui = await open(() => ({
    ...base,
    hosts: [
      { host: "lab-1", agents: [view("worker-one", "lab-1", { age_ms: age })] },
      { host: "lab-2", agents: [view("worker-two", "lab-2", { age_ms: age })] },
    ],
  }));
  const poll = async () => {
    ui.intervals.find((timer) => timer.ms === 5000).fn();
    await ui.settle();
  };
  const doc = ui.context.document;
  const old = cards(ui)[1];
  doc.activeElement = old.children[0];
  age += 2 * MIN;
  await poll();
  assert.notEqual(cards(ui)[1], old, "the poll drew new cards");
  assert.equal(cards(ui)[1].children[0].focused, true, "the summary of the same machine has the focus");
  assert.notEqual(cards(ui)[0].children[0].focused, true, "no other card takes the focus");
  // Without a focused card, a redraw moves the focus nowhere.
  doc.activeElement = ui.el("body");
  age += 2 * MIN;
  await poll();
  assert.deepEqual(
    cards(ui).map((card) => card.children[0].focused === true),
    [false, false],
  );
});

test("a field without a value does not show", async () => {
  const empty = {
    load_1m: null,
    memory_free_mb: null,
    disk_free_mb: null,
    builds: 0,
    build_limit: null,
    runner: "none",
    usage: null,
    windows: null,
    capacity: null,
  };
  const hosts = [
    { host: "lab-1", agents: [view("worker-one", "lab-1", empty)] },
    { host: "lab-2", agents: [view("worker-two", "lab-2", { ...empty, builds: 3 })] },
    { host: "lab-3", agents: [view("worker-three", "lab-3", { ...empty, builds: 0, build_limit: 2 })] },
  ];
  const ui = await open({ ...base, hosts, host_history: null });
  assert.equal(part(cards(ui)[0], "host-facts"), "");
  assert.equal(rows(cards(ui)[0])[0].textContent, "worker-one · 1 min ago");
  assert.equal(part(cards(ui)[1], "host-facts"), "builds 3");
  assert.equal(part(cards(ui)[2], "host-facts"), "builds 0/2");
  for (const card of cards(ui)) {
    assert.doesNotMatch(card.textContent, /-(?:\s|$)|none|null|undefined|NaN/);
    assert.equal(svgs(card).length, 0);
  }
});

// Issue #677: the broker takes the setting of the newest snapshot that has one; the card shows the same one, and only a number.
test("the build limit on a card is the newest setting of the machine", async () => {
  for (const [newest, older, builds] of [
    [null, 2, "builds 1/2"],
    [3, 2, "builds 1/3"],
    ["off", 2, "builds 1"],
    ["load", 2, "builds 1"],
    [null, null, "builds 1"],
  ]) {
    const agents = [
      view("worker-one", "lab-1", { age_ms: MIN, build_limit: newest }),
      view("worker-two", "lab-1", { age_ms: 2 * MIN, build_limit: older }),
    ];
    const ui = await open({ ...base, hosts: [{ host: "lab-1", agents }], host_history: null });
    const facts = `load 1.5/8 · 4.1 GB memory free · 90 GB disk free · ${builds} · runner idle`;
    assert.equal(part(cards(ui)[0], "host-facts"), facts);
  }
});

test("a size is in GB or TB", async () => {
  for (const [mb, text] of [
    [0, "0 GB"],
    [52, "0.052 GB"],
    [512, "0.51 GB"],
    [4096, "4.1 GB"],
    [42_300, "42 GB"],
    [999_499, "999 GB"],
    [999_500, "1 TB"],
    [3_308_870, "3.3 TB"],
    [12_000_000, "12 TB"],
  ]) {
    const hosts = [{ host: "lab-1", agents: [view("worker-one", "lab-1", { disk_free_mb: mb })] }];
    const ui = await open({ ...base, hosts });
    assert.ok(part(cards(ui)[0], "host-facts").includes(`${text} disk free`), `${mb}: ${cards(ui)[0].textContent}`);
  }
});

test("the folded section says how many machines there are and what is not normal", async () => {
  const one = (host, extra) => ({ host, agents: [view("agent-" + host, host, { builds: 0, ...extra })] });
  const heading = async (...hosts) => (await open({ ...base, hosts })).el("hosts-heading").textContent;
  assert.equal(await heading(one("a")), "Hosts: 1 machine");
  assert.equal(
    await heading(
      one("a", { builds: 2 }),
      one("b", { runner: "busy", flags: ["overloaded"] }),
      one("c", { flags: ["low-memory"] }),
      one("d", { flags: ["low-disk"] }),
      // An old snapshot does not say that the machine is busy now.
      one("e", { builds: 5, stale: true, flags: ["stale", "overloaded"] }),
      one("f"),
    ),
    "Hosts: 6 machines · 2 busy · 1 high load · 1 low memory · 1 low disk · 1 stale",
  );
});

test("Hosts is closed by default, below Fleet, and the browser remembers the choice", async () => {
  const snapshot = { ...base, hosts: [{ host: "lab-1", agents: [view("worker-one", "lab-1")] }] };
  const ui = await open(snapshot);
  assert.equal(ui.el("section-hosts").open, false);
  assert.equal(ui.el("section-fleet").open, true);
  ui.el("section-hosts").open = true;
  ui.el("section-hosts").ontoggle();
  assert.equal(JSON.parse(ui.storage.get("coor.console.sections")).hosts, true);
  assert.equal((await open(snapshot, { storage: ui.storage })).el("section-hosts").open, true);
  // A choice that an older page saved has no hosts key: the default stays.
  const older = new Map([["coor.console.sections", JSON.stringify({ fleet: true, leases: false })]]);
  assert.equal((await open(snapshot, { storage: older })).el("section-hosts").open, false);
  const order = [...ui.html.matchAll(/<details id="(section-[a-z]+)"/g)].map((match) => match[1]);
  assert.deepEqual(order.slice(0, 4), ["section-fleet", "section-hosts", "section-runners", "section-leases"]);
});

test("an open card stays open after a poll, and the same text is not drawn again", async () => {
  let age = MIN;
  const ui = await open(() => ({
    ...base,
    hosts: [
      { host: "lab-1", agents: [view("worker-one", "lab-1", { age_ms: age })] },
      { host: "lab-2", agents: [view("worker-two", "lab-2", { age_ms: age })] },
    ],
  }));
  const poll = async () => {
    ui.intervals.find((timer) => timer.ms === 5000).fn();
    await ui.settle();
  };
  const [, second] = cards(ui);
  second.open = true;
  age += 5000;
  await poll();
  assert.equal(cards(ui)[1], second, "the age text is the same, so the card is the same");
  age += MIN;
  await poll();
  assert.notEqual(cards(ui)[1], second);
  assert.match(cards(ui)[1].textContent, /2 min ago/);
  assert.deepEqual(cards(ui).map((card) => card.open), [false, true]);
});

// Issue #374: each usage window with a reading, the highest first; local is not a missing reading.
test("an agent line shows the usage windows that have a reading", async () => {
  const win = (window, percent, model = null) => ({ window, model, percent, resets_at: null, measured_at: at });
  const hosts = [
    {
      host: "lab-1",
      agents: [
        view("worker-one", "lab-1", {
          windows: [win("session_5h", 43), win("week", 99), win("week_model", 34, "fable"), { window: "month" }],
        }),
        view("worker-two", "lab-1", { usage: null, windows: [win("week", null)] }),
        view("worker-three", "lab-1", { usage: null, windows: [] }),
        view("worker-four", "lab-1", { usage: null, windows: null }),
      ],
    },
  ];
  const ui = await open({ ...base, hosts, host_history: null });
  assert.deepEqual(
    rows(cards(ui)[0]).map((row) => row.textContent),
    [
      "worker-four · capacity full · 1 min ago",
      "worker-one · usage wk 99%, 5h 43%, wk fable 34% · capacity full · 1 min ago",
      "worker-three · usage local · capacity full · 1 min ago",
      "worker-two · capacity full · 1 min ago",
    ],
  );
  // An older broker sends no windows: the single value shows as before.
  const old = view("worker-one", "lab-1");
  delete old.windows;
  const older = await open({ ...base, hosts: [{ host: "lab-1", agents: [old] }], host_history: null });
  assert.match(rows(cards(older)[0])[0].textContent, /usage claude 40% · capacity/);
});

test("a bad view from the broker is dropped, not drawn", async () => {
  const hosts = [{ host: "lab-1", agents: [{ agent_id: "worker-one", host: "lab-1" }, view("worker-two", "lab-1")] }];
  const ui = await open({ ...base, hosts, host_history: null });
  assert.deepEqual(
    rows(cards(ui)[0]).map((row) => row.dataset.agent),
    ["worker-two"],
  );
});
