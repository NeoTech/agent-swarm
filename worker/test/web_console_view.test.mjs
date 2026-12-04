// Web console DOM checks for issue #109, using WHATWG DOM semantics and a local VM without network access.
import assert from "node:assert/strict";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import { webConsolePage } from "../dist/web_console_page.js";
import { Element, descendants } from "./support/fake_dom.mjs";

const snapshot = () => ({
  agents: [
    { agent_id: "z-worker", role: "worker", last_seen: "2026-11-30T12:05:00Z" },
    { agent_id: "a-reader", role: "reader", last_seen: "2026-11-30T12:00:00Z" },
    { agent_id: "m-admin", role: "admin", last_seen: "2026-11-30T12:02:00Z" },
  ],
  leases: [
    { key: "issue:109", holder: "z-worker" },
    { key: "file:other/target/pr-42", holder: "z-worker" },
    { key: "file:repo/pr-7", holder: "m-admin" },
  ],
  messages: [
    {
      seq: 1,
      from: "z-worker",
      to: "all",
      body: "Check #109 and #42. <img src=x onerror=alert(1)>",
      ts: "2026-11-30T12:00:00Z",
    },
  ],
  last_seq: 1,
  broker_time: "2026-11-30T12:06:00Z",
});
async function page(writable, storedTheme = null, showServices = true, aliases = []) {
  const html = webConsolePage(writable);
  const elements = new Map([...html.matchAll(/id="([^"]+)"/g)].map((match) => [match[1], new Element()]));
  const root = new Element("html");
  const timers = [],
    saved = new Map(storedTheme ? [["theme", storedTheme]] : []);
  const document = {
    addEventListener() {},
    getElementById: (id) => elements.get(id) ?? null,
    createElement: (tag) => new Element(tag),
    createTextNode: (text) => String(text),
    createDocumentFragment: () => new Element(),
    documentElement: root,
    querySelectorAll: (selector) =>
      selector.includes("role") ? [...elements].filter(([id]) => id.startsWith("role-")).map(([, node]) => node) : [],
  };
  for (const [id, node] of elements) {
    if (id.startsWith("role-")) node.dataset.role = id.slice(5) === "all" ? "" : id.slice(5);
  }
  elements.get("services").checked = showServices;
  let data = { ...snapshot(), aliases };
  const context = {
    addEventListener() {},
    TextEncoder,
    document,
    fetch: async (path) => ({
      ok: true,
      json: async () =>
        path === "/console/channels"
          ? { channels: ["example/repo"] }
          : {
              ...structuredClone(data),
              messages: data.messages.filter(
                (message) => message.seq > Number(new URL(path, "https://localhost").searchParams.get("after") ?? 0),
              ),
            },
    }),
    setInterval: (callback, delay) => timers.push({ callback, delay }),
    setTimeout() {},
    localStorage: { getItem: (key) => saved.get(key) ?? null, setItem: (key, value) => saved.set(key, value) },
    matchMedia: () => ({ matches: true, addEventListener() {} }),
    confirm: () => true,
    crypto: { randomUUID: () => "test-nonce" },
    console,
    Date: class extends Date {
      static now() {
        return Date.parse("2026-11-30T12:06:00Z");
      }
    },
  };
  context.window = context;
  runInNewContext(html.match(/<script>([\s\S]*?)<\/script>/)[1], context);
  const el = (id) => {
    assert.ok(elements.has(id), `missing #${id}`);
    return elements.get(id);
  };
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(el("channel").value, "example/repo");
  return {
    html,
    context,
    el,
    root,
    saved,
    timers,
    setData: (next) => {
      data = next;
    },
  };
}
const agents = (view) => view.el("fleet").children.map((row) => row.children[0].textContent);
const links = (element) => descendants(element).filter((node) => node.tagName === "A");

for (const writable of [false, true]) {
  test(`console links use the channel and safe text nodes (${writable ? "full" : "read-only"})`, async () => {
    const view = await page(writable);
    const fleetLinks = links(view.el("fleet"));
    assert.ok(fleetLinks.some((link) => link.href === "https://github.com/example/repo/issues/109"));
    assert.ok(fleetLinks.some((link) => link.href === "https://github.com/other/target/pull/42"));
    assert.ok(fleetLinks.some((link) => link.href === "https://github.com/example/repo/pull/7"));
    const messageLinks = links(view.el("messages"));
    assert.deepEqual(
      messageLinks.map((link) => link.href),
      ["https://github.com/example/repo/issues/109", "https://github.com/example/repo/issues/42"],
    );
    for (const link of [...fleetLinks, ...messageLinks]) {
      assert.equal(link.target, "_blank");
      assert.match(link.rel, /noopener/);
    }
    assert.match(view.el("messages").textContent, /<img src=x onerror=alert\(1\)>/);
    assert.ok(!descendants(view.el("messages")).some((node) => node.tagName === "IMG"));
  });

  test(`sort and filters survive snapshots (${writable ? "full" : "read-only"})`, async () => {
    const view = await page(writable);
    // Issue #199: the default order puts agents with live leases first, then the others by last seen.
    assert.deepEqual(agents(view), ["z-worker", "m-admin", "a-reader"]);
    view.el("sort-agent").onclick();
    assert.deepEqual(agents(view), ["a-reader", "m-admin", "z-worker"]);
    view.el("sort-agent").onclick();
    assert.deepEqual(agents(view), ["z-worker", "m-admin", "a-reader"]);
    view.el("sort-role").onclick();
    assert.deepEqual(agents(view), ["m-admin", "a-reader", "z-worker"]);
    view.el("sort-last_seen").onclick();
    assert.deepEqual(agents(view), ["a-reader", "m-admin", "z-worker"]);
    view.el("sort-leases").onclick();
    assert.deepEqual(agents(view), ["a-reader", "m-admin", "z-worker"]);
    view.el("role-worker").onclick();
    assert.deepEqual(agents(view), ["z-worker"]);
    await runInNewContext("refresh()", view.context);
    assert.deepEqual(agents(view), ["z-worker"]);
    view.el("role-all").onclick();
    view.el("agent-filter").value = "M-ADMIN";
    view.el("agent-filter").oninput();
    assert.deepEqual(agents(view), ["m-admin"]);
    view.el("agent-filter").value = "";
    view.el("agent-filter").oninput();
    view.el("search").value = "109";
    view.el("search").oninput();
    assert.deepEqual(agents(view), ["z-worker"]);
    assert.match(view.el("leases").textContent, /issue:109/);
    assert.doesNotMatch(view.el("leases").textContent, /pr-42/);
    assert.match(view.el("messages").textContent, /Check #109/);
    await runInNewContext("refresh()", view.context);
    assert.equal(view.el("search").value, "109");
    assert.deepEqual(agents(view), ["z-worker"]);
    view.el("search").value = "no-match";
    view.el("search").oninput();
    assert.equal(view.el("fleet").children.length, 0);
    assert.equal(view.el("leases").children.length, 0);
    assert.equal(view.el("messages").children.length, 0);
    view.el("clear-search").onclick();
    assert.equal(view.el("search").value, "");
    assert.equal(view.el("fleet").children.length, 3);
    assert.equal(view.el("services").checked, true);
    assert.equal(view.el("messages").children.length, 1);
  });
}

test("theme selection is stored and minute timer updates relative times", async () => {
  const view = await page(false, "dark");
  assert.equal(view.root.getAttribute("data-theme"), "dark");
  assert.equal(view.el("theme").value, "dark");
  view.el("theme").value = "light";
  view.el("theme").onchange();
  assert.equal(view.saved.get("theme"), "light");
  assert.equal(view.root.getAttribute("data-theme"), "light");
  view.el("theme").value = "auto";
  view.el("theme").onchange();
  assert.equal(view.saved.get("theme"), "auto");
  assert.equal(view.root.getAttribute("data-theme"), "auto");
  const first = descendants(view.el("fleet")).find((node) => node.tagName === "TIME");
  assert.equal(first.title, "2026-11-30T12:05:00.000Z");
  assert.equal(first.textContent, "1m");
  assert.equal(first.getAttribute("aria-label"), "1 min ago");
  view.context.Date = class extends Date {
    static now() {
      return Date.parse("2026-11-30T12:07:00Z");
    }
  };
  view.timers.find((timer) => timer.delay === 60000).callback();
  assert.equal(descendants(view.el("fleet")).find((node) => node.tagName === "TIME").textContent, "2m");
});

test("fleet hides service roles by default and shows names, hover IDs and agent inspection", async () => {
  const view = await page(false, null, false, [{ agent_id: "z-worker", name: "Pilot <script>" }]);
  assert.deepEqual(agents(view), ["Pilot <script>"]);
  const row = view.el("fleet").children[0];
  assert.equal(row.title, "z-worker");
  row.onclick();
  assert.match(view.el("status").textContent, /Agent ID: z-worker/);
  assert.match(view.el("messages").textContent, /Pilot <script> → all/);
  assert.match(view.el("leases").textContent, /issue:109.*Pilot <script>/);
  view.el("agent-filter").value = "pilot";
  view.el("agent-filter").oninput();
  assert.deepEqual(agents(view), ["Pilot <script>"]);
  view.el("agent-filter").value = "";
  view.el("agent-filter").oninput();
  view.el("role-reader").onclick();
  assert.deepEqual(agents(view), ["a-reader"]);
  view.el("role-all").onclick();
  view.el("services").checked = true;
  view.el("services").onchange();
  assert.deepEqual(agents(view), ["Pilot <script>", "m-admin", "a-reader"]);
  view.el("services").checked = false;
  view.el("services").onchange();
  assert.deepEqual(agents(view), ["Pilot <script>"]);
});

test("malformed repository keys stay text and Clear resets all filters", async () => {
  const view = await page(false);
  const next = snapshot();
  next.leases.push({ key: "file:javascript:alert(1)/pr-42", holder: "z-worker" });
  next.leases.push({ key: "file:../pr-42", holder: "z-worker" });
  next.leases.push({ key: "file:other/target/extra/pr-42", holder: "z-worker" });
  view.setData(next);
  await runInNewContext("refresh()", view.context);
  assert.equal(links(view.el("leases")).length, 3);
  assert.match(view.el("leases").textContent, /javascript:alert/);
  view.el("search").value = "unknown";
  view.el("search").oninput();
  view.el("agent-filter").value = "unknown";
  view.el("agent-filter").oninput();
  view.el("role-worker").onclick();
  view.el("clear-filters").onclick();
  assert.equal(view.el("search").value, "");
  assert.equal(view.el("agent-filter").value, "");
  assert.equal(view.el("role-all").getAttribute("aria-pressed"), "true");
  assert.equal(view.el("fleet").children.length, 1);
  assert.equal(view.el("services").checked, false);
});

test("full login has owner chips and safe profile cards; viewers have CLI help only", async () => {
  const view = await page(true);
  const data = snapshot();
  Object.assign(data.agents[0], {
    owner: "ExampleUser",
    contact: "<img src=x onerror=alert(1)>",
    purpose: "Build checks",
    profile_groups: ["fleet"],
    tokens: [
      {
        token_id: "public-id",
        role: "worker",
        issued_at: "2026-11-30T12:00:00Z",
        issued_by: "admin",
        expires_at: "2026-12-30T12:00:00Z",
        state: "live",
      },
    ],
    live_leases: [{ key: "issue:119", age_ms: 120000 }],
    events: [{ event: "message", ts: Date.parse("2026-11-30T12:00:00Z") }],
  });
  view.setData(data);
  await runInNewContext("refresh()", view.context);
  const chips = view.el("owner-filters").children;
  chips.find((chip) => chip.textContent === "ExampleUser").onclick();
  assert.deepEqual(agents(view), ["z-worker"]);
  const row = view.el("fleet").children[0];
  assert.equal(row.children[1].textContent, "ExampleUser");
  row.onclick();
  const card = view.el("agent-card");
  for (const text of [
    "ExampleUser",
    "Build checks",
    "profile groups: fleet",
    "public-id",
    "issued_at",
    "issued_by",
    "expires_at",
    "Last activity",
    "age 2 min",
    "message",
    "<img src=x onerror=alert(1)>",
  ])
    assert.ok(card.textContent.includes(text), text);
  assert.ok(!descendants(card).some((node) => node.tagName === "IMG"));
  assert.equal(card.hidden, false);
  // The 5 s poll keeps an open card and shows the fresh profile data.
  data.agents[0].purpose = "Release checks";
  view.setData(data);
  await runInNewContext("refresh()", view.context);
  assert.equal(card.hidden, false);
  assert.ok(card.textContent.includes("Release checks"));
  data.agents.splice(0, 1);
  view.setData(data);
  await runInNewContext("refresh()", view.context);
  assert.equal(card.hidden, true);
  data.agents.unshift({ agent_id: "z-worker", role: "worker" });
  view.setData(data);
  await runInNewContext("refresh()", view.context);
  assert.equal(card.hidden, true);
  view.el("clear-filters").onclick();
  assert.equal(view.el("fleet").children.length, 1);
  assert.equal(view.el("services").checked, false);
  for (const writable of [false, true]) {
    const ui = await page(writable);
    ui.el("agent-help-panel").hidden = true;
    ui.el("agent-help").onclick();
    assert.equal(ui.el("agent-help-panel").hidden, false);
    assert.equal(ui.el("agent-help").getAttribute("aria-expanded"), "true");
    const commands = ui.el("agent-help-commands").children;
    assert.equal(commands.length, 3);
    const copied = [];
    ui.context.navigator = { clipboard: { writeText: async (text) => copied.push(text) } };
    for (const command of commands) {
      command.children.at(-1).onclick();
      await new Promise((resolve) => setImmediate(resolve));
      assert.equal(copied.at(-1), command.children[0].textContent);
    }
    assert.match(ui.html, /Operator runbook/);
    // The agent help panel links the daily operator runbook (#114), not the outage runbook.
    assert.match(ui.html, /docs\/operator-runbook\.md" target="_blank" rel="noopener noreferrer">Operator runbook</);
    assert.match(ui.html, /Ask the owner first/);
    if (!writable) {
      assert.match(ui.html, /An admin does these steps/);
      assert.doesNotMatch(ui.html, /id="agent-card"|id="owner-filters"/);
    }
  }
});

// Issue #150: an agent whose tokens are all revoked or expired is hidden and not counted until Retired is selected.
test("retired agents are hidden by default and the Retired chip shows them", async () => {
  const view = await page(false);
  const data = snapshot();
  data.agents[0].token_state = "live";
  data.agents[1].token_state = "none";
  data.agents.push(
    { agent_id: "fleet-dude", role: "worker", token_state: "ended", last_seen: "2026-11-20T12:00:00Z" },
    { agent_id: "gh-1.console", role: "worker", token_state: "ended", last_seen: "2026-11-30T11:00:00Z" },
  );
  view.setData(data);
  await runInNewContext("refresh()", view.context);
  assert.deepEqual(agents(view), ["z-worker", "m-admin", "a-reader"]);
  assert.equal(view.el("fleet-heading").textContent, "Fleet (3)");
  assert.equal(view.el("jump-fleet").textContent, "Fleet (3)");
  assert.equal(view.el("retired").getAttribute("aria-pressed"), "false");
  view.el("role-worker").onclick();
  assert.equal(view.el("fleet-heading").textContent, "Fleet (1 of 3)");
  view.el("retired").onclick();
  assert.equal(view.el("retired").getAttribute("aria-pressed"), "true");
  assert.deepEqual(agents(view), ["z-worker", "gh-1.console", "fleet-dude"]);
  assert.equal(view.el("fleet-heading").textContent, "Fleet (3 of 5)");
  assert.equal(JSON.parse(view.saved.get("coor.console.view")).retired, true);
  const reloaded = await page(false);
  reloaded.saved.set("coor.console.view", view.saved.get("coor.console.view"));
  reloaded.setData(data);
  await runInNewContext("loadView(); refresh()", reloaded.context);
  assert.deepEqual(agents(reloaded), ["z-worker", "gh-1.console", "fleet-dude"]);
  view.el("clear-filters").onclick();
  assert.equal(view.el("retired").getAttribute("aria-pressed"), "false");
  // Clear also hides services; the ended agents leave the total again.
  assert.deepEqual(agents(view), ["z-worker"]);
  assert.equal(view.el("fleet-heading").textContent, "Fleet (1 of 3)");
});

// Issue #162: retired agents are not recipients, and an owner with only retired agents has no chip, until Retired is selected.
test("retired agents leave the To list and the owner chips until Retired is selected", async () => {
  const view = await page(true);
  const data = snapshot();
  Object.assign(data.agents[0], { owner: "LiveOwner", token_state: "live" });
  data.agents.push({ agent_id: "fleet-dude", role: "worker", owner: "GoneOwner", token_state: "ended" });
  view.setData(data);
  await runInNewContext("refresh()", view.context);
  const options = () => view.el("to-list").children.map((option) => option.dataset.value);
  const chips = () => view.el("owner-filters").children.map((chip) => chip.textContent);
  assert.ok(options().includes("z-worker"));
  assert.ok(!options().includes("fleet-dude"));
  assert.deepEqual(chips(), ["All owners", "LiveOwner", "No owner"]);
  view.el("retired").onclick();
  assert.ok(options().includes("fleet-dude"));
  assert.deepEqual(chips(), ["All owners", "GoneOwner", "LiveOwner", "No owner"]);
  // A selected owner keeps its chip after Retired is cleared, so the operator can clear it.
  view
    .el("owner-filters")
    .children.find((chip) => chip.textContent === "GoneOwner")
    .onclick();
  view.el("retired").onclick();
  assert.deepEqual(chips(), ["All owners", "GoneOwner", "LiveOwner", "No owner"]);
  view.el("owner-filters").children[0].onclick();
  assert.deepEqual(chips(), ["All owners", "LiveOwner", "No owner"]);
});
