// Usage windows of NeoTech/agent-swarm#374: three windows pass the broker check, a damaged window is dropped alone, each name and the bounds of percent are pinned; an in-memory SQLite database only.
import assert from "node:assert/strict";
import { test } from "node:test";
import { HostDesk, hostFlags, hostView, parseSnapshot } from "../dist/host_snapshot.js";
import { storage } from "./support/sqlite.mjs";

const at = "2026-12-06T10:00:00Z";
const win = (window, percent, extra = {}) => ({
  window,
  model: null,
  percent,
  resets_at: null,
  measured_at: at,
  ...extra,
});
const body = (windows) => ({ host: "h-1", measured_at: at, cores: 4, windows });
const three = () => [
  win("session_5h", 43, { resets_at: "2026-12-06T15:00:00Z" }),
  win("week", 99),
  win("week_model", 34, { model: "fable" }),
];

test("a snapshot with three windows passes and keeps each window", () => {
  const result = parseSnapshot(body(three()));
  assert.equal(result.ok, true);
  assert.deepEqual(result.value.windows, three());
  assert.equal(parseSnapshot(body(null)).value.windows, null);
  assert.equal(parseSnapshot({ host: "h-1", measured_at: at, cores: 4 }).value.windows, null);
  // A local model: no window at all, kept as an empty list apart from null.
  assert.deepEqual(parseSnapshot(body([])).value.windows, []);
});

test("each window name is accepted and any other name drops that window alone", () => {
  for (const name of ["session_5h", "week"])
    assert.equal(parseSnapshot(body([win(name, 1)])).value.windows.length, 1, name);
  assert.equal(parseSnapshot(body([win("week_model", 1, { model: "sonnet" })])).value.windows.length, 1);
  for (const name of ["month", "Week", "week model", "", 5, null, "constructor"]) {
    const result = parseSnapshot(body([win("week", 50), win(name, 1)]));
    assert.equal(result.ok, true, String(name));
    assert.deepEqual(
      result.value.windows.map((w) => w.window),
      ["week"],
      String(name),
    );
  }
});

test("resets_at is null without a percent", () => {
  const reset = "2026-12-08T00:00:00Z";
  const none = parseSnapshot(body([win("week", null, { resets_at: reset })])).value.windows;
  assert.equal(none[0].resets_at, null);
  const read = parseSnapshot(body([win("week", 5, { resets_at: reset })])).value.windows;
  assert.equal(read[0].resets_at, reset);
});

test("percent is a number from 0 to 100, or null for no reading", () => {
  for (const good of [0, 100, 0.5, 99.9, null])
    assert.equal(parseSnapshot(body([win("week", good)])).value.windows.length, 1, String(good));
  for (const bad of [-0.1, 100.1, 101, "50", NaN, Infinity, {}, []])
    assert.deepEqual(
      parseSnapshot(body([win("session_5h", 7), win("week", bad)])).value.windows.map((w) => w.window),
      ["session_5h"],
      String(bad),
    );
});

test("a damaged window is dropped alone and the other windows stay", () => {
  const lists = [
    [
      win("session_5h", 43),
      win("week", 101),
      win("week_model", 34, { model: "fable", resets_at: "soon" }),
      win("week_model", 10, { model: "Bad Model/x" }),
      win("week_model", 10),
      win("week", 5, { model: "fable" }),
    ],
    [win("week", 5, { note: "free text" }), win("week", 5, { measured_at: "yesterday" }), "week", null],
    [win("week", 60), win("week", 61), win("week_model", null)],
  ];
  const kept = lists.flatMap((list) => {
    const result = parseSnapshot(body(list));
    assert.equal(result.ok, true);
    return result.value.windows.map((w) => [w.window, w.percent, w.model]);
  });
  // Only the damaged windows go: the healthy window of each list stays, and the snapshot is not refused.
  assert.deepEqual(kept, [
    ["session_5h", 43, null],
    ["week", 60, null],
    ["week_model", null, null],
  ]);
});

test("a window list that is not a list, or is too long, refuses the snapshot", () => {
  for (const bad of ["week", {}, 5, Array.from({ length: 7 }, () => win("week", 1))])
    assert.equal(parseSnapshot(body(bad)).ok, false, JSON.stringify(bad));
  const six = Array.from({ length: 6 }, (_, n) => win("week_model", n, { model: `m${n}` }));
  assert.equal(parseSnapshot(body(six)).ok, true);
});

test("usage-near-limit counts each window, and a stored row keeps the windows", () => {
  const near = parseSnapshot(body([win("session_5h", 10), win("week", 90)])).value;
  assert.ok(hostFlags(near, false).includes("usage-near-limit"));
  assert.ok(!hostFlags(parseSnapshot(body([win("week", 84)])).value, false).includes("usage-near-limit"));
  const desk = new HostDesk(storage());
  const view = desk.store("worker-one", parseSnapshot(body(three())).value, 1000);
  assert.equal(view.windows.length, 3);
  assert.deepEqual(desk.latest(1000).get("worker-one").windows, three());
  // A row from before #374 has no windows key.
  const old = JSON.stringify({ host: "h-1", measured_at: at, cores: 4, usage: null });
  assert.equal(hostView("worker-two", old, 1000, 1000).windows, null);
});
