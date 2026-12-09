// Web console Status column of NeoTech/agent-swarm#268, from WHATWG DOM APIs and the shared cases of schema/agent-status-cases.json; local stubs only.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { runInNewContext } from "node:vm";
import { test } from "node:test";
import { browser } from "./helpers/web_console_browser.mjs";
import { descendants as all } from "./support/fake_dom.mjs";

const descendants = (node, tag) => all(node).filter((child) => child.tagName === tag.toUpperCase());
import { webConsoleStatus } from "../dist/web_console_status.js";

const shared = JSON.parse(await readFile(new URL("../../schema/agent-status-cases.json", import.meta.url), "utf8"));
// The test clock of the shared cases: HH:MM in UTC, with MM-DD first on a different day.
const utcClock = (ms, now) => {
  const time = new Date(ms).toISOString(),
    today = new Date(now).toISOString();
  return time.slice(0, 10) === today.slice(0, 10) ? time.slice(11, 16) : `${time.slice(5, 10)} ${time.slice(11, 16)}`;
};

test("each shared status case gives the same line and result as the TUI", () => {
  const context = {};
  runInNewContext(`${webConsoleStatus}\nthis.statusTexts = statusTexts;`, context);
  const now = Date.parse(shared.broker_time);
  assert.equal(shared.cases.length, 15);
  for (const item of shared.cases)
    assert.deepEqual(
      { ...context.statusTexts(item.status, now, utcClock) },
      { line: item.line, result: item.result },
      JSON.stringify(item.status),
    );
});

const now = Date.parse(shared.broker_time);
const snapshot = async () => ({
  ok: true,
  json: async () => ({
    agents: [
      ...shared.cases.slice(0, 4).map((item, index) => ({
        agent_id: `agent-${index}`,
        role: "worker",
        last_seen: shared.broker_time,
        live_state: "live",
        status: item.status,
      })),
      {
        agent_id: "agent-html",
        role: "worker",
        last_seen: shared.broker_time,
        live_state: "live",
        status: shared.cases[10].status,
      },
      // An old client: the broker sends status null. An older broker sends no field.
      { agent_id: "old-null", role: "worker", last_seen: shared.broker_time, live_state: "live", status: null },
      { agent_id: "old-none", role: "worker", last_seen: shared.broker_time, live_state: "live" },
    ],
    leases: [],
    messages: [],
    last_seq: 0,
    broker_time: now,
  }),
});
const statusCell = (ui, id) =>
  ui
    .el("fleet")
    .children.find((row) => row.title === id)
    .children.find((cell) => cell.className === "col-status");

test("the Fleet table has a Status column with the state, its age and the last result", async () => {
  for (const writable of [false, true]) {
    const ui = await browser({ channels: ["example/repo"], snapshot, writable, now });
    await ui.settle();
    assert.match(ui.html, /<th class="col-status">Status<\/th>/);
    const stopped = statusCell(ui, "agent-3");
    const [state, result] = descendants(stopped, "span");
    assert.match(state.textContent, /^stopped: HOLD from coordinator since \d\d:\d\d \(18 min\)$/);
    assert.equal(state.className, "agent-status status-stopped");
    assert.equal(result.textContent, "last: RESULT: DONE draft PR #5333");
    assert.equal(result.className, "agent-result");
    assert.equal(stopped.title, `${state.textContent}\n${result.textContent}`);
    assert.match(statusCell(ui, "agent-0").textContent, /^in session since \d\d:\d\d \(11 min\)$/);
    assert.match(statusCell(ui, "agent-1").textContent, /^sleeping: idle x5 until \d\d:\d\d \(3 min\)/);
    assert.match(statusCell(ui, "agent-2").textContent, /^usage limit until (?:\D*\d\d\D+)?\d\d:\d\d \(1 h 33 min\)$/);
  }
});

test("status text is plain text, and an old client has an empty Status cell", async () => {
  const ui = await browser({ channels: ["example/repo"], snapshot, now });
  await ui.settle();
  const cell = statusCell(ui, "agent-html");
  // Only the two text spans: no element comes from the agent text.
  assert.deepEqual(
    descendants(cell, "span").map((node) => node.children.every((child) => typeof child === "string")),
    [true, true],
  );
  assert.equal(descendants(cell, "img").length, 0);
  assert.equal(descendants(cell, "b").length, 0);
  assert.match(cell.textContent, /<img src=x onerror=alert\(1\)>/);
  for (const id of ["old-null", "old-none"]) {
    const old = statusCell(ui, id);
    assert.equal(old.children.length, 0, id);
    assert.equal(old.title ?? "", "", id);
  }
});
