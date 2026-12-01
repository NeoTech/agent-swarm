// Browser behavior from WHATWG DOM/Fetch and Web Storage APIs, exercised with an isolated script context.
import assert from "node:assert/strict";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import { webConsolePage } from "../dist/web_console_page.js";

async function browser({
  channels = [],
  saved = "",
  storageFails = false,
  listFails = false,
  writable = false,
  snapshot,
} = {}) {
  const elements = new Map();
  const node = () => ({
    value: "",
    textContent: "",
    children: [],
    hidden: false,
    disabled: false,
    append(child) {
      this.children.push(child);
    },
    replaceChildren() {
      this.children = [];
    },
  });
  const el = (id) => {
    if (!elements.has(id)) elements.set(id, node());
    return elements.get(id);
  };
  const requests = [],
    intervals = [],
    timeouts = [],
    stored = [];
  let sequence = 0;
  const context = {
    document: { getElementById: el, createElement: node },
    localStorage: {
      getItem() {
        if (storageFails) throw new Error("Storage disabled");
        return saved;
      },
      setItem(key, value) {
        if (storageFails) throw new Error("Storage disabled");
        stored.push([key, value]);
      },
    },
    fetch: async (path, options) => {
      requests.push({ path, options });
      if (path === "/console/channels")
        return { ok: !listFails, status: listFails ? 503 : 200, json: async () => ({ channels }) };
      if (snapshot) return snapshot(path, options);
      sequence++;
      return {
        ok: true,
        json: async () => ({
          agents: [],
          leases: [],
          messages: [{ seq: sequence, body: path }],
          last_seq: sequence,
          gap: true,
        }),
      };
    },
    setInterval(fn, ms) {
      intervals.push({ fn, ms });
    },
    setTimeout(fn, ms) {
      timeouts.push({ fn, ms });
    },
    crypto: { randomUUID: () => "test-browser-nonce" },
    confirm: () => true,
  };
  const html = webConsolePage(writable);
  runInNewContext(html.match(/<script>([\s\S]*)<\/script>/)[1], context);
  const settle = () => new Promise((resolve) => setImmediate(resolve));
  await settle();
  return { el, requests, intervals, timeouts, stored, settle, html };
}

test("both logins load the same selector and open a single known channel", async () => {
  for (const writable of [false, true]) {
    const ui = await browser({ channels: ["example/only"], writable });
    assert.match(ui.html, /<select id="channel">/);
    assert.deepEqual(
      ui.el("channel").children.map((option) => option.textContent),
      ["example/only", "Other"],
    );
    assert.equal(ui.el("channel").value, "example/only");
    assert.equal(ui.el("other-label").hidden, true);
    assert.equal(ui.requests[1].path, "/v1/channels/example/only/console?after=0");
    assert.deepEqual(ui.stored, [["coor.console.channel", "example/only"]]);
    assert.equal(ui.intervals[0].ms, 5000);
    assert.match(ui.el("updated").textContent, /^\d{4}-\d{2}-\d{2}T/);
    assert.match(ui.el("status").textContent, /older messages expired/);
    await ui.intervals[0].fn();
    await ui.settle();
    assert.match(ui.requests.at(-1).path, /after=1$/);
  }
});

test("multiple channels wait for a choice and remember it", async () => {
  const ui = await browser({ channels: ["example/one", "example/two"] });
  assert.equal(ui.requests.length, 1);
  ui.el("channel").value = "example/two";
  ui.el("channel").onchange();
  ui.el("load").onclick();
  await ui.settle();
  assert.match(ui.requests.at(-1).path, /example\/two\/console\?after=0$/);
  assert.equal(ui.stored.at(-1)[1], "example/two");
  const restored = await browser({ channels: ["example/one", "example/two"], saved: "example/two" });
  assert.equal(restored.el("channel").value, "example/two");
  assert.match(restored.requests.at(-1).path, /example\/two\/console/);
});

test("Other handles no channels, remembered custom names, and disabled storage", async () => {
  const ui = await browser({ storageFails: true });
  assert.equal(ui.el("other-label").hidden, false);
  for (const invalid of ["example/.", "example/..", "invalid", "example/repo/extra"]) {
    ui.el("other").value = invalid;
    ui.el("load").onclick();
    assert.equal(ui.requests.length, 1);
  }
  ui.el("other").value = "Example/Custom";
  ui.el("load").onclick();
  await ui.settle();
  assert.match(ui.requests.at(-1).path, /example\/custom\/console/);
  const restored = await browser({ saved: "example/custom", channels: ["example/one", "example/two"] });
  assert.equal(restored.el("channel").value, "");
  assert.equal(restored.el("other").value, "example/custom");
  assert.match(restored.requests.at(-1).path, /example\/custom\/console/);
});

test("failed channel discovery leaves manual selection available", async () => {
  const ui = await browser({ listFails: true });
  assert.equal(ui.el("load").disabled, false);
  assert.match(ui.el("status").textContent, /Channel list is unavailable/);
  ui.el("other").value = "example/manual";
  ui.el("load").onclick();
  await ui.settle();
  assert.match(ui.requests.at(-1).path, /example\/manual\/console/);
});

test("switching channels clears the cursor and old messages", async () => {
  const ui = await browser({ channels: ["example/one", "example/two"], saved: "example/one" });
  ui.el("channel").value = "example/two";
  ui.el("load").onclick();
  await ui.settle();
  assert.match(ui.requests.at(-1).path, /example\/two\/console\?after=0$/);
  assert.doesNotMatch(ui.el("messages").textContent, /example\/one/);
  assert.match(ui.el("messages").textContent, /example\/two/);
});

test("failed refresh keeps the last successful update time", async () => {
  let fail = false;
  const ui = await browser({
    channels: ["example/one"],
    snapshot: async () =>
      fail
        ? { ok: false, status: 503 }
        : { ok: true, json: async () => ({ agents: [], leases: [], messages: [], last_seq: 0 }) },
  });
  const last = ui.el("updated").textContent;
  assert.match(last, /^\d{4}-/);
  fail = true;
  ui.intervals[0].fn();
  await ui.settle();
  assert.equal(ui.el("updated").textContent, last);
  assert.match(ui.el("status").textContent, /View is stale/);
});

test("channel changes cannot mix data while a refresh is in flight", async () => {
  let release;
  const ui = await browser({
    channels: ["example/one", "example/two"],
    saved: "example/one",
    snapshot: () =>
      new Promise((resolve) => {
        release = resolve;
      }),
  });
  ui.el("channel").value = "example/two";
  ui.el("load").onclick();
  assert.equal(ui.requests.length, 2);
  release({
    ok: true,
    json: async () => ({ agents: [], leases: [], messages: [{ seq: 5, body: "first" }], last_seq: 5 }),
  });
  await ui.settle();
  ui.el("load").onclick();
  assert.match(ui.requests.at(-1).path, /example\/two\/console\?after=0$/);
  assert.equal(ui.el("messages").textContent, "");
  release({ ok: true, json: async () => ({ agents: [], leases: [], messages: [], last_seq: 0 }) });
  await ui.settle();
});

test("a pending send retains its channel and nonce on retry", async () => {
  const ui = await browser({
    channels: ["example/one", "example/two"],
    saved: "example/one",
    writable: true,
    snapshot: async (path) =>
      path.endsWith("/messages")
        ? { ok: false, status: 503 }
        : { ok: true, json: async () => ({ agents: [], leases: [], messages: [], last_seq: 0 }) },
  });
  ui.el("to").value = "worker";
  ui.el("body").value = "Check the build.";
  ui.el("submit").onclick();
  await ui.settle();
  const first = ui.requests.at(-1);
  assert.match(first.path, /example\/one\/messages$/);
  ui.el("channel").value = "example/two";
  ui.el("load").onclick();
  assert.equal(ui.requests.at(-1), first);
  ui.el("submit").onclick();
  await ui.settle();
  assert.equal(ui.requests.at(-1).path, first.path);
  assert.equal(ui.requests.at(-1).options.body, first.options.body);
});
