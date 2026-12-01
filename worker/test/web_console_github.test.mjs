// Browser lease metadata checks from GitHub REST API and WHATWG Fetch/Web Storage; all requests use local stubs.
import assert from "node:assert/strict";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const data = {
  agents: [{ agent_id: "worker", role: "worker" }],
  leases: [
    { key: "issue:125", holder: "worker" },
    { key: "file:repo/pr-125", holder: "worker" },
    { key: "file:other/project/pr-7", holder: "worker" },
    { key: "review", pr: 125, holder: "worker" },
  ],
  messages: [{ seq: 1, body: "Only a message #999", kind: "lease", lease: { key: "issue:998", op: "release" } }],
  last_seq: 1,
};
const metadata = {
  title: "A title <script>unsafe</script>",
  labels: [
    { name: "merge-ready", color: "00ff00" },
    { name: "P2", color: "ff0000" },
    { name: "bad", color: "red;display:none" },
  ],
};
const response = (status = 200, body = metadata, headers = {}) => ({
  ok: status === 200,
  status,
  json: async () => body,
  headers: { get: (name) => headers[name] ?? null },
});
async function page(options = {}) {
  const calls = [];
  const view = await browser({
    channels: ["example/repo"],
    ...options,
    snapshot: async (path, init) => {
      if (!path.startsWith("https://api.github.com/")) return response(200, data);
      calls.push({ path, init });
      return options.github ? options.github(path) : response();
    },
  });
  await view.settle();
  return { ...view, calls };
}

test("live lease views share metadata, safe chips and persistent cache; messages do not fetch", async () => {
  const view = await page();
  assert.deepEqual(
    view.calls.map(({ path }) => path),
    ["https://api.github.com/repos/example/repo/issues/125", "https://api.github.com/repos/other/project/issues/7"],
  );
  assert.equal(view.calls[0].init.credentials, "omit");
  assert.equal(view.calls[0].init.referrerPolicy, "no-referrer");
  for (const id of ["fleet", "leases"]) {
    assert.match(view.el(id).textContent, /A title <script>unsafe<\/script>/);
    const nodes = descendants(view.el(id), "span");
    const chips = nodes.filter((node) => node.className === "github-label");
    assert.deepEqual(
      chips.slice(0, 2).map((node) => node.textContent),
      ["P2", "merge-ready"],
    );
    assert.equal(chips[0].style.backgroundColor, "#ff0000");
    assert.ok(!chips.some((chip) => chip.textContent === "bad"));
    assert.ok(nodes.some((node) => node.title?.includes("bad")));
    assert.ok(nodes.some((node) => node.className === "github-title" && node.title === metadata.title));
    assert.equal(descendants(view.el(id), "script").length, 0);
  }
  assert.doesNotMatch(view.el("messages").textContent, /A title/);
  for (const id of ["fleet", "leases"]) {
    assert.ok(
      descendants(view.el(id), "a").some(
        (node) => node.textContent === "review" && node.href === "https://github.com/example/repo/pull/125",
      ),
    );
    assert.equal(descendants(view.el(id), "span").filter((node) => node.className === "github-title").length, 4);
  }
  const reload = await page({ storage: view.storage });
  assert.equal(reload.calls.length, 0);
  assert.match(reload.el("leases").textContent, /A title/);
  for (const [key, raw] of view.storage) {
    if (key.startsWith("coor.github.issue.")) {
      const cached = JSON.parse(raw);
      cached.expires = Date.now() - 1;
      view.storage.set(key, JSON.stringify(cached));
    }
  }
  assert.equal((await page({ storage: view.storage })).calls.length, 2);
});

test("404 and failed requests leave plain keys and do not repeat on each refresh", async () => {
  for (const github of [
    () => response(404),
    () => {
      throw new Error("offline");
    },
    () => response(200, { title: 9 }),
  ]) {
    const view = await page({ github });
    await runInNewContext("refresh()", view.context);
    await view.settle();
    assert.equal(view.calls.length, 2);
    assert.match(view.el("leases").textContent, /issue:125/);
    assert.doesNotMatch(view.el("leases").textContent, /A title/);
    assert.equal(view.el("status").textContent, "Updated.");
  }
});

for (const status of [403, 429])
  test(`HTTP ${status} pauses all calls across reload until reset`, async () => {
    const reset = Date.now() + 120000;
    const view = await page({
      github: () => response(status, {}, { "x-ratelimit-reset": String(Math.ceil(reset / 1000)), "retry-after": "60" }),
    });
    assert.equal(view.calls.length, 1);
    const reload = await page({ storage: view.storage });
    assert.equal(reload.calls.length, 0);
    reload.context.Date = class extends Date {
      static now() {
        return reset + 2000;
      }
    };
    await runInNewContext("refresh()", reload.context);
    await reload.settle();
    assert.equal(reload.calls.length, 2);
  });

test("disabled storage still shares in-memory answers", async () => {
  const view = await page({ storageFails: true });
  await runInNewContext("refresh()", view.context);
  await view.settle();
  assert.equal(view.calls.length, 2);
});
