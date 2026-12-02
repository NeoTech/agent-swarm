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

test("recipients have no default and include all, channel groups and named agents", async () => {
  const ui = await setup();
  const startup = ui.requests.length;
  assert.match(ui.html, /<select id="to"/);
  assert.equal(ui.el("to").value, "");
  assert.deepEqual(
    descendants(ui.el("to"), "option").map((n) => [n.value, n.textContent]),
    [
      ["", "Select a recipient"],
      ["all", "all (fleet)"],
      ["group:build", "group:build"],
      ["group:review", "group:review"],
      ["worker-one", "One"],
    ],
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
  assert.ok(descendants(ui.el("to"), "option").some((option) => option.value === "group:ops"));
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
