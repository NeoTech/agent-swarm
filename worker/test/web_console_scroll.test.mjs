// Console poll redraws keep the scroll position (issue #149), using WHATWG DOM and CSSOM View semantics on local mocks.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser } from "./helpers/web_console_browser.mjs";
import { Element } from "./support/fake_dom.mjs";

const ROW = 20;
const agent = (id, tokens = []) => ({
  agent_id: id,
  role: "worker",
  owner: "ops",
  last_seen: new Date(Date.now() - 120_000).toISOString(),
  tokens,
});

async function console149() {
  let data = {
    agents: ["alpha", "bravo", "charlie", "delta"].map((id) => agent(id)),
    leases: [],
    messages: [],
    last_seq: 0,
    broker_time: Date.now(),
  };
  const snapshot = async () => ({ ok: true, json: async () => structuredClone(data) });
  const ui = await browser({ channels: ["example/repo"], snapshot, writable: true });
  const win = ui.context.window;
  win.scrollBy = (x, y) => {
    win.scrollY += y;
  };
  win.scrollTo = (x, y) => {
    win.scrollY = y;
  };
  // A small layout model: the open agent card sits above the fleet rows, each child is one row high.
  const card = ui.el("agent-card"),
    fleet = ui.el("fleet");
  Element.prototype.getBoundingClientRect = function () {
    const index = fleet.children.indexOf(this);
    if (index < 0) return { top: 0, bottom: 0 };
    const top = (card.hidden ? 0 : card.children.length * ROW) + index * ROW - win.scrollY;
    return { top, bottom: top + ROW };
  };
  const poll = async () => {
    ui.intervals.find((timer) => timer.ms === 5000).fn();
    await ui.settle();
  };
  return {
    ui,
    win,
    card,
    fleet,
    poll,
    set: (next) => {
      data = { ...data, ...next };
    },
  };
}

test("a poll with no change keeps the fleet rows and the open profile card", async () => {
  const { ui, card, fleet, poll } = await console149();
  fleet.children[1].onclick();
  const rows = [...fleet.children],
    cardChildren = [...card.children];
  assert.equal(rows.length, 4);
  await poll();
  assert.ok(
    fleet.children.every((row, index) => row === rows[index]),
    "the fleet rows are not drawn again",
  );
  assert.ok(
    card.children.every((child, index) => child === cardChildren[index]),
    "the profile card is not drawn again",
  );
  assert.equal(ui.el("agent-card").hidden, false);
});

test("a poll that grows the profile card keeps the visible row at the same screen position", async () => {
  const { win, card, fleet, poll, set } = await console149();
  fleet.children[1].onclick();
  win.scrollY = 3 * ROW + card.children.length * ROW;
  const anchor = fleet.children[3];
  const before = anchor.getBoundingClientRect().top;
  set({
    agents: ["alpha", "bravo", "charlie", "delta"].map((id) =>
      agent(id, id === "bravo" ? [{ token_id: "t-1", role: "worker", state: "live" }] : []),
    ),
  });
  await poll();
  assert.ok(card.children.length > 0);
  const now = fleet.children.find((row) => row.title === "delta");
  assert.equal(now.getBoundingClientRect().top, before, "the visible row does not move");
});

test("a row click after a kept redraw shows the newest snapshot of its agent", async () => {
  const { ui, fleet, poll, set } = await console149();
  const row = fleet.children[0];
  set({
    agents: ["alpha", "bravo", "charlie", "delta"].map((id) =>
      agent(id, id === "alpha" ? [{ token_id: "t-9", role: "worker", state: "live" }] : []),
    ),
  });
  await poll();
  assert.equal(fleet.children[0], row, "the fleet row is kept");
  row.onclick();
  assert.match(ui.el("agent-card").textContent, /token_id: t-9/);
});
