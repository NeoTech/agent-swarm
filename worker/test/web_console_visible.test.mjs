// The web console makes no request while its tab is hidden (NeoTech/agent-swarm#691); Page Visibility of the WHATWG HTML standard, local stubs only.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser } from "./helpers/web_console_browser.mjs";

const lease = (n) => ({ key: `issue:${n}`, kind: "work", holder: "agent-a", taken_ms: 1, expires_ms: 2 });
const answer = (over = {}) => ({ agents: [], leases: [], messages: [], last_seq: 0, broker_time: 1, ...over });

function show(ui, state) {
  ui.context.document.visibilityState = state;
  ui.context.document.onvisibilitychange();
}
async function ticks(ui) {
  for (const { fn } of ui.intervals) fn();
  for (const { fn } of ui.timeouts.splice(0)) fn();
  for (let i = 0; i < 5; i++) await ui.settle();
}
const paths = (ui) => ui.requests.splice(0).map((request) => request.path.replace(/\?.*/, ""));
const CONSOLE = "/v1/channels/example/repo/console";

test("a hidden tab makes no request, and a tab that is shown again asks at once", async () => {
  const ui = await browser({
    channels: ["example/repo"],
    snapshot: async () => ({ ok: true, json: async () => answer() }),
  });
  await ticks(ui);
  assert.ok(paths(ui).includes(CONSOLE));
  show(ui, "hidden");
  await ticks(ui);
  await ticks(ui);
  assert.deepEqual(paths(ui), []);
  // No timer runs here: the event alone starts the requests.
  show(ui, "visible");
  await ui.settle();
  assert.deepEqual(paths(ui).sort(), ["/health", CONSOLE]);
  await ticks(ui);
  assert.ok(paths(ui).includes(CONSOLE));
});

test("a backlog and the GitHub titles stop when the tab gets hidden", async () => {
  const document = {};
  const seen = [];
  const ui = await browser({
    document,
    channels: ["example/repo"],
    snapshot: async (path) => {
      seen.push(path);
      // The person leaves the tab while the first title is on its way.
      if (path.startsWith("/console/github/")) document.visibilityState = "hidden";
      const leases = [lease(1), lease(2), lease(3)];
      return { ok: true, headers: new Map(), json: async () => answer({ leases, last_seq: 500 }) };
    },
  });
  await ticks(ui);
  const titles = () => seen.filter((path) => path.startsWith("/console/github/")).length;
  assert.equal(titles(), 1);
  ui.requests.splice(0);
  await ticks(ui);
  assert.deepEqual(paths(ui), []);
  show(ui, "visible");
  await ui.settle();
  assert.ok(paths(ui).includes(CONSOLE));
});

test("a page that opens in a background tab asks for the first time when it is shown", async () => {
  const hidden = { visibilityState: "hidden" };
  const ui = await browser({ channels: ["example/repo"], document: hidden });
  await ticks(ui);
  assert.deepEqual(paths(ui), []);
  show(ui, "visible");
  for (let i = 0; i < 5; i++) await ui.settle();
  const first = paths(ui);
  assert.equal(first.filter((path) => path === "/console/channels").length, 1);
  assert.ok(first.includes(CONSOLE));
  show(ui, "hidden");
  show(ui, "visible");
  await ui.settle();
  assert.ok(!paths(ui).includes("/console/channels"), "the channel list is read one time");
});
