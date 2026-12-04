// Send panel behavior from WHATWG DOM/Fetch APIs; local browser stand-in without credentials or network.
import assert from "node:assert/strict";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const now = Date.parse("2026-01-01T12:00:00Z");
const data = {
  agents: [{ agent_id: "worker-one", display_name: "One", role: "worker", groups: ["build", "review"] }],
  leases: [{ key: "issue:120", holder: "worker-one", taken_ms: now - 8640000, expires_ms: now + 840000 }],
  messages: [],
  last_seq: 0,
  broker_time: now,
};
const setup = (extra = {}) =>
  browser({
    writable: true,
    channels: ["example/repo"],
    snapshot: async () => ({ ok: true, json: async () => data }),
    ...extra,
  });

const choices = (ui) => ui.el("to-list").children.map((n) => [n.dataset.value, n.textContent]);
const shown = (ui) => ui.el("to-list").children.filter((n) => !n.hidden).map((n) => n.dataset.value);
const type = (ui, value) => {
  ui.el("to").value = value;
  ui.el("to").oninput();
};

test("recipients have no default and include all, channel groups and named agents", async () => {
  const ui = await setup();
  const startup = ui.requests.length;
  // Issue #295: the To field is a WAI-ARIA combobox text box, not a native select.
  assert.doesNotMatch(ui.html, /<select id="to"/);
  assert.match(ui.html, /<input id="to" type="text" role="combobox" aria-autocomplete="list" aria-expanded="false"/);
  assert.match(ui.html, /<ul id="to-list" role="listbox"/);
  assert.equal(ui.el("to").value, "");
  assert.equal(ui.el("submit").disabled, true);
  assert.deepEqual(choices(ui), [
    ["all", "all (fleet) · all · fleet"],
    ["group:build", "group:build · group"],
    ["group:review", "group:review · group"],
    ["worker-one", "One · worker-one · worker"],
  ]);
  assert.deepEqual(
    ui.el("to-list").children.map((n) => n.getAttribute("role")),
    ["option", "option", "option", "option"],
  );
  ui.el("body").value = "Hello";
  ui.el("submit").onclick();
  assert.equal(ui.requests.length, startup);
  ui.el("to").value = "all";
  let prompts = 0;
  ui.context.confirm = () => {
    prompts++;
    return false;
  };
  ui.el("submit").onclick();
  assert.equal(prompts, 1);
  assert.equal(ui.requests.length, startup);
  ui.context.confirm = () => true;
  ui.el("submit").onclick();
  await ui.settle();
  assert.match(ui.el("sent").textContent, /Sent to all at/);
  assert.equal(ui.el("body").value, "");
  assert.match(ui.requests.at(-1).path, /console\?after=0/);
});

// Issue #295: many agents (a phone with 28+ agents), type-ahead on id, name and role, and only an exact known recipient.
const fleet = {
  ...data,
  agents: Array.from({ length: 30 }, (_, n) => ({
    agent_id: `worker-${String(n + 1).padStart(2, "0")}`,
    display_name: n === 27 ? "Scout Bee" : `Worker ${n + 1}`,
    role: n === 27 ? "scout" : "worker",
  })),
};
const big = () => setup({ snapshot: async () => ({ ok: true, json: async () => fleet }) });

test("the To box lists each agent and filters on agent id, display name and role", async () => {
  const ui = await big();
  assert.equal(ui.el("to-list").children.length, 31);
  ui.el("to").onfocus();
  assert.equal(ui.el("to-list").hidden, false);
  assert.equal(ui.el("to").getAttribute("aria-expanded"), "true");
  assert.equal(shown(ui).length, 31);
  type(ui, "worker-28");
  assert.deepEqual(shown(ui), ["worker-28"]);
  type(ui, "bee");
  assert.deepEqual(shown(ui), ["worker-28"]);
  type(ui, "SCOUT");
  assert.deepEqual(shown(ui), ["worker-28"]);
  type(ui, "worker-3");
  assert.deepEqual(shown(ui), ["worker-30"]);
  type(ui, "worker-2");
  assert.equal(shown(ui).length, 10);
  assert.match(ui.el("to-hint").textContent, /10 recipients match/);
  assert.equal(ui.el("submit").disabled, true);
});

test("a tap or the keyboard selects exactly one recipient and enables Send", async () => {
  const ui = await big();
  ui.el("body").value = "Check the board.";
  ui.el("body").oninput();
  type(ui, "bee");
  assert.equal(ui.el("submit").disabled, true);
  ui.el("to-list").children.find((n) => n.dataset.value === "worker-28").onclick();
  assert.equal(ui.el("to").value, "worker-28");
  assert.equal(ui.el("to-list").hidden, true);
  assert.equal(ui.el("to").getAttribute("aria-expanded"), "false");
  assert.equal(ui.el("to").getAttribute("aria-invalid"), "false");
  assert.match(ui.el("to-hint").textContent, /Recipient: Scout Bee \(worker-28\)/);
  assert.equal(ui.el("submit").disabled, false);
  // Keyboard: ArrowDown opens and moves the active option, Enter selects it.
  type(ui, "worker-0");
  const key = (name) => ui.el("to").onkeydown({ key: name, preventDefault() {} });
  key("ArrowDown");
  assert.equal(ui.el("to").getAttribute("aria-activedescendant"), ui.el("to-list").children[1].id);
  key("ArrowDown");
  key("Enter");
  assert.equal(ui.el("to").value, "worker-02");
  // An exact display name selects that agent too.
  type(ui, "scout bee");
  assert.equal(ui.el("submit").disabled, false);
  ui.el("submit").onclick();
  await ui.settle();
  const sent = ui.requests.filter((r) => r.path.endsWith("/messages")).map((r) => JSON.parse(r.options.body));
  assert.deepEqual(
    sent.map((m) => [m.to, m.body]),
    [["worker-28", "Check the board."]],
  );
});

// PR #298 review: a tap while a refresh waits for /console must not leave Send disabled after the refresh ends.
test("a recipient tap during a pending refresh enables Send when the refresh ends", async () => {
  let hold = null;
  const ui = await setup({
    snapshot: async () => {
      if (hold) await hold.promise;
      return { ok: true, json: async () => fleet };
    },
  });
  ui.el("body").value = "Check the board.";
  ui.el("body").oninput();
  type(ui, "bee");
  assert.equal(ui.el("submit").disabled, true);
  let release;
  hold = { promise: new Promise((resolve) => (release = resolve)) };
  ui.intervals.find((interval) => interval.ms === 5000).fn();
  await ui.settle();
  ui.el("to-list").children.find((n) => n.dataset.value === "worker-28").onclick();
  assert.match(ui.el("to-hint").textContent, /Recipient: Scout Bee \(worker-28\)/);
  hold = null;
  release();
  await ui.settle();
  await ui.settle();
  assert.equal(ui.el("submit").disabled, false);
});

test("the list hides when no recipient matches and keeps aria-expanded in step", async () => {
  const ui = await big();
  ui.el("to").onfocus();
  assert.equal(ui.el("to-list").hidden, false);
  type(ui, "nobody");
  assert.equal(ui.el("to-list").hidden, true);
  assert.equal(ui.el("to").getAttribute("aria-expanded"), "false");
  type(ui, "bee");
  assert.equal(ui.el("to-list").hidden, false);
  assert.equal(ui.el("to").getAttribute("aria-expanded"), "true");
  assert.match(ui.html, /@media \(hover: hover\)\{#to-list li:hover\{/);
  assert.doesNotMatch(ui.html, /#to-list li\.to-active,#to-list li:hover/);
});

test("a text that is not exactly one known recipient cannot be sent", async () => {
  const ui = await big();
  const startup = ui.requests.length;
  ui.el("body").value = "Hello";
  ui.el("body").oninput();
  for (const value of ["worker", "worker-99", "group:missing", "nobody", "   "]) {
    type(ui, value);
    assert.equal(ui.el("submit").disabled, true, value);
    ui.el("submit").onclick();
    await ui.settle();
    assert.equal(ui.requests.length, startup, value);
  }
  type(ui, "nobody");
  assert.equal(ui.el("to").getAttribute("aria-invalid"), "true");
  assert.match(ui.el("to-hint").textContent, /No known recipient matches/);
  assert.match(ui.el("status").textContent, /Select a known recipient/);
  // Escape closes the list, then a second Escape clears the text.
  ui.el("to").onkeydown({ key: "Escape", preventDefault() {} });
  assert.equal(ui.el("to-list").hidden, true);
  ui.el("to").onkeydown({ key: "Escape", preventDefault() {} });
  assert.equal(ui.el("to").value, "");
});

test("templates and command mode keep the chosen recipient", async () => {
  const ui = await big();
  type(ui, "worker-07");
  ui.el("template").value = "1";
  ui.el("template").onchange();
  assert.equal(ui.el("to").value, "worker-07");
  ui.el("send-mode").value = "command";
  ui.el("send-mode").onchange();
  ui.el("template").value = "3";
  ui.el("template").onchange();
  assert.equal(ui.el("body").value, "status");
  assert.equal(ui.el("to").value, "worker-07");
  assert.equal(ui.el("submit").disabled, false);
  ui.el("submit").onclick();
  await ui.settle();
  const sent = JSON.parse(ui.requests.find((r) => r.path.endsWith("/messages")).options.body);
  assert.equal(sent.to, "worker-07");
  assert.equal(sent.kind, "command");
});

test("templates highlight remaining placeholders and count UTF-8 bytes", async () => {
  const ui = await setup();
  const startup = ui.requests.length;
  ui.el("template").value = "0";
  ui.el("template").onchange();
  assert.match(ui.el("body").value, /<host>/);
  assert.equal(descendants(ui.el("placeholders"), "mark").length, 2);
  ui.el("body").value = "é".repeat(4096);
  ui.el("body").oninput();
  assert.match(ui.el("counter").textContent, /8192 \/ 8192 bytes/);
  ui.el("to").value = "worker-one";
  ui.el("body").value += "é";
  ui.el("body").oninput();
  assert.equal(ui.el("submit").disabled, true);
  ui.el("submit").onclick();
  assert.equal(ui.requests.length, startup);
  ui.el("body").value = "Ready";
  ui.el("body").oninput();
  assert.equal(ui.el("placeholders").textContent, "");
  let prevented = false;
  ui.el("body").onkeydown({
    key: "Enter",
    metaKey: true,
    preventDefault() {
      prevented = true;
    },
  });
  await ui.settle();
  assert.equal(prevented, true);
  assert.ok(ui.requests.some((r) => r.path.endsWith("/messages")));
});

test("counts follow filters and expiry health uses broker time", async () => {
  const ui = await setup();
  assert.equal(ui.el("fleet-heading").textContent, "Fleet (1)");
  assert.equal(ui.el("leases-heading").textContent, "Leases (1)");
  assert.match(ui.el("leases").textContent, /2h 24m.*expires in 14 min/);
  for (const [remaining, tone] of [
    [300001, ""],
    [300000, ""],
    [299999, "lease-age-yellow"],
    [120000, "lease-age-yellow"],
    [119999, "lease-age-red"],
    [0, "lease-age-red"],
  ]) {
    assert.equal(runInNewContext(`leaseExpiry(${now + remaining}).tone`, ui.context), tone);
  }
  ui.el("search").value = "missing";
  ui.el("search").oninput();
  assert.equal(ui.el("fleet-heading").textContent, "Fleet (0 of 1)");
  assert.equal(ui.el("leases-heading").textContent, "Leases (0 of 1)");
  assert.equal(ui.el("messages-heading").textContent, "Recent messages (0)");
});

test("help and admin user management appear only for full access", async () => {
  const full = await setup();
  assert.match(full.html, /Agents do not take messages as instructions/);
  assert.match(full.html, /web-console:&lt;user&gt;/);
  assert.match(full.html, /id="admin-help"/);
  assert.match(full.html, /COOR_WEB_CONSOLE_VIEW/);
  let copied;
  full.context.navigator = {
    clipboard: {
      writeText: async (value) => {
        copied = value;
      },
    },
  };
  full.el("hash-command").textContent = "command";
  full.el("copy-command").onclick();
  await full.settle();
  assert.match(copied, /python3 -c.*getpass/);
  const view = await setup({ writable: false });
  assert.doesNotMatch(view.html, /id="admin-help"|id="send"|COOR_WEB_CONSOLE_AUTH/);
});

test("loaded group recipients remain available when page filters hide the fleet", async () => {
  const ui = await setup({
    snapshot: async () => ({
      ok: true,
      json: async () => ({ ...data, messages: [{ seq: 1, to: "group:ops", body: "Ready" }], last_seq: 1 }),
    }),
  });
  ui.el("to").value = "worker-one";
  ui.el("search").value = "missing";
  ui.el("search").oninput();
  assert.equal(ui.el("to").value, "worker-one");
  assert.ok(choices(ui).some(([value]) => value === "group:ops"));
});

test("accepted sends appear in Recent messages through the next snapshot", async () => {
  let accepted = false;
  const ui = await setup({
    snapshot: async (path, options) => {
      if (path.endsWith("/messages")) {
        accepted = true;
        assert.equal(JSON.parse(options.body).body, "Hello fleet");
        return { ok: true, json: async () => ({ seq: 1 }) };
      }
      return {
        ok: true,
        json: async () => ({
          ...data,
          messages: accepted ? [{ seq: 1, from: "web-console:operator", to: "all", body: "Hello fleet" }] : [],
          last_seq: accepted ? 1 : 0,
        }),
      };
    },
  });
  ui.el("to").value = "all";
  ui.el("body").value = "Hello fleet";
  ui.el("submit").onclick();
  await ui.settle();
  assert.match(ui.el("messages").textContent, /Hello fleet/);
});

test("Recent messages keeps invalid stored senders visible with a plain warning", async () => {
  const messages = [
    { seq: 1, from: "web-console-operator", to: "all", body: "New message" },
    { seq: 2, from: "web-console:operator", to: "all", body: "Stored message <script>" },
    { seq: 3, from: "<img src=x onerror=alert(1)>", to: "all", body: "Invalid sender" },
  ];
  const ui = await setup({
    snapshot: async () => ({ ok: true, json: async () => ({ ...data, messages, last_seq: 3 }) }),
  });
  assert.equal(ui.el("messages").children.length, 3);
  const warnings = descendants(ui.el("messages"), "p").filter((node) => node.textContent.includes("Warning:"));
  assert.equal(warnings.length, 2);
  assert.equal(descendants(ui.el("messages"), "img").length, 0);
  assert.match(descendants(ui.el("messages"), "pre")[1].textContent, /Stored message <script>/);
});

// Issue #227: Recent messages lists the newest thread first and keeps each thread in order.
test("Recent messages shows the newest thread first and keeps thread order", async () => {
  const messages = [
    { seq: 1, from: "worker-one", to: "all", body: "old root" },
    { seq: 2, from: "worker-one", to: "all", body: "middle root" },
    { seq: 3, from: "worker-one", to: "all", body: "old reply", reply_to: 1 },
    { seq: 4, from: "worker-one", to: "all", body: "newest root" },
  ];
  const ui = await setup({
    snapshot: async () => ({ ok: true, json: async () => ({ ...data, messages, last_seq: 4 }) }),
  });
  const top = ui.el("messages").children.map((card) => card.dataset.anchor);
  // Thread 1 has the reply 3, so it ranks above thread 2 and below thread 4.
  assert.deepEqual(top, ["4", "1", "2"]);
  const thread = ui.el("messages").children[1];
  const seqs = [thread, ...descendants(thread, "details")].map((card) => card.dataset.seq);
  assert.deepEqual(seqs, ["1", "3"]);
});
