// A hidden tab of the web console asks once a minute and still gives its alerts (NeoTech/agent-swarm#691); Page Visibility of the WHATWG HTML standard, local stubs only.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser } from "./helpers/web_console_browser.mjs";

const lease = (n) => ({ key: `issue:${n}`, kind: "work", holder: "agent-a", taken_ms: 1, expires_ms: 2 });
const answer = (over = {}) => ({ agents: [], leases: [], messages: [], last_seq: 0, broker_time: 1, ...over });
const START = Date.UTC(2026, 11, 29);
const CONSOLE = "/v1/channels/example/repo/console";

function show(ui, state) {
  ui.context.document.visibilityState = state;
  ui.context.document.onvisibilitychange();
}
/** A page with a test clock. `pass(ms, step)` moves the clock in steps and runs each timer that is due. */
async function open(options) {
  const clock = { now: START };
  const ui = await browser({ channels: ["example/repo"], now: () => clock.now, ...options });
  const settle = async () => {
    for (let i = 0; i < 5; i++) await ui.settle();
  };
  await settle();
  const due = ui.intervals.map(({ ms }) => START + ms);
  const pass = async (ms, step = 1000) => {
    for (const end = clock.now + ms; clock.now < end; ) {
      clock.now += step;
      for (const { fn } of ui.timeouts.splice(0)) fn();
      for (const [index, { fn, ms: every }] of ui.intervals.entries()) {
        if (clock.now < due[index]) continue;
        due[index] = clock.now + every;
        fn();
      }
      await settle();
    }
  };
  return { ui, clock, pass, settle };
}
const paths = (ui) => ui.requests.splice(0).map((request) => request.path.replace(/\?.*/, ""));
const empty = async () => ({ ok: true, json: async () => answer() });

test("a hidden tab asks for one snapshot a minute, and a tab that is shown again asks at once", async () => {
  const { ui, pass, settle } = await open({ snapshot: empty });
  paths(ui);
  await pass(60_000);
  assert.equal(paths(ui).filter((path) => path === CONSOLE).length, 12);
  show(ui, "hidden");
  await pass(55_000);
  assert.deepEqual(paths(ui), []);
  await pass(5_000);
  assert.deepEqual(paths(ui), [CONSOLE]);
  await pass(600_000);
  assert.deepEqual(paths(ui), Array(10).fill(CONSOLE));
  // No timer runs here: the event alone starts the requests.
  show(ui, "visible");
  await settle();
  assert.deepEqual(paths(ui).sort(), ["/health", CONSOLE]);
  await pass(5_000);
  assert.deepEqual(paths(ui), [CONSOLE]);
});

test("a browser that runs the timers of a hidden tab once a minute does not make the tab slower", async () => {
  const { ui, clock, pass, settle } = await open({ snapshot: empty });
  show(ui, "hidden");
  paths(ui);
  // Each run comes a little early.
  await pass(5 * 59_900, 59_900);
  assert.deepEqual(paths(ui), Array(5).fill(CONSOLE));
  // The clock of the computer goes back one hour: the tab still asks.
  clock.now -= 3_600_000;
  for (const { fn } of ui.intervals) fn();
  await settle();
  assert.deepEqual(paths(ui), [CONSOLE]);
});

test("a hidden tab with notifications on gives the message alert, the title count and the stalled alert", async () => {
  const notes = [];
  const agent = (stalled) => ({
    agent_id: "agent-a",
    role: "worker",
    streams: 1,
    unread: 0,
    status: { state: "session", stale: false, stalled },
  });
  const state = { agents: [agent(false)], messages: [] };
  const { ui, pass, settle } = await open({
    notification: Object.assign(
      function Notification(_title, options) {
        notes.push(options.body);
      },
      { permission: "granted", requestPermission: async () => "granted" },
    ),
    snapshot: async (path) => {
      const after = Number(new URL(path, "https://localhost").searchParams.get("after"));
      const messages = state.messages.filter(({ seq }) => seq > after);
      const over = { viewer: "web-console-operator", agents: state.agents, last_seq: state.messages.length };
      return { ok: true, json: async () => answer({ ...over, messages }) };
    },
  });
  ui.el("notifications").onclick();
  await settle();
  show(ui, "hidden");
  const ts = new Date(START).toISOString();
  state.messages = [{ seq: 1, kind: "msg", from: "agent-a", to: "all", body: "Look here", notify: true, ts }];
  state.agents = [agent(true)];
  await pass(60_000);
  assert.deepEqual(notes.sort(), ["agent-a is stalled", "agent-a: Look here"]);
  assert.equal(ui.context.document.title, "(2) coor console");
  // The same alerts do not come again, also when the tab is shown.
  await pass(120_000);
  show(ui, "visible");
  await settle();
  assert.equal(notes.length, 2);
});

test("a hidden tab reads all pages of the new messages, and asks for no GitHub title", async () => {
  const document = {};
  const { ui, pass, settle } = await open({
    document,
    snapshot: async (path) => {
      // The person leaves the tab while the first title is on its way.
      if (path.startsWith("/console/github/")) document.visibilityState = "hidden";
      const after = Number(new URL(path, "https://localhost").searchParams.get("after"));
      const messages =
        after < 300 ? [{ seq: after + 100, kind: "event", from: "agent-a", to: "all", body: "text" }] : [];
      const leases = [lease(1), lease(2), lease(3)];
      return { ok: true, headers: new Map(), json: async () => answer({ leases, messages, last_seq: 300 }) };
    },
  });
  const title = (path) => path.startsWith("/console/github/");
  assert.equal(paths(ui).filter(title).length, 1);
  // The other two pages of the messages come at once, not one each minute.
  await pass(3_000);
  assert.deepEqual(paths(ui), [CONSOLE, CONSOLE]);
  show(ui, "visible");
  await settle();
  assert.ok(paths(ui).some(title));
});

test("a page that opens in a background tab loads one time, then asks once a minute", async () => {
  const { ui, pass, settle } = await open({ document: { visibilityState: "hidden" }, snapshot: empty });
  assert.deepEqual(paths(ui).sort(), ["/console/channels", "/health", CONSOLE].sort());
  await pass(60_000);
  assert.deepEqual(paths(ui), [CONSOLE]);
  show(ui, "visible");
  await settle();
  assert.deepEqual(paths(ui).sort(), ["/health", CONSOLE], "the channel list is read one time");
});
