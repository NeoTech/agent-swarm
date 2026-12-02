// Console poll redraws keep the scroll position (issue #149), using WHATWG DOM and CSSOM View semantics on local mocks.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser } from "./helpers/web_console_browser.mjs";
import { Element } from "./support/fake_dom.mjs";

const ROW = 20;
// Issue #219: one fixed clock for the snapshots and the page. A separate Date.now() for each agent gave
// last_seen values 1 ms apart on a slow runner, which changed the sort order and redrew the fleet.
const NOW = Date.parse("2026-01-01T12:00:00Z");
const agent = (id, tokens = []) => ({
  agent_id: id,
  role: "worker",
  owner: "ops",
  last_seen: new Date(NOW - 120_000).toISOString(),
  tokens,
});

async function console149() {
  let data = {
    agents: ["alpha", "bravo", "charlie", "delta"].map((id) => agent(id)),
    leases: [],
    messages: [],
    last_seq: 0,
    broker_time: NOW,
  };
  const snapshot = async () => ({ ok: true, json: async () => structuredClone(data) });
  const ui = await browser({ channels: ["example/repo"], snapshot, writable: true, now: NOW });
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

test("a mouse or focus on a row does not open the profile card; a click or Enter opens it", async () => {
  const { ui, fleet } = await console149();
  // A desktop browser with a mouse: before the fix, (hover: hover) opened the card on mouseenter.
  ui.context.matchMedia = () => ({ matches: true, addEventListener() {} });
  const row = fleet.children[2];
  for (const handler of [row.onmouseenter, row.onmouseover, row.onfocus]) handler?.();
  assert.equal(ui.el("agent-card").hidden, true, "hover and focus open no card");
  row.onkeydown({ target: row, key: "Enter", preventDefault() {} });
  assert.equal(ui.el("agent-card").hidden, false);
  assert.match(ui.el("agent-card").textContent, /Agent ID: charlie/);
  assert.equal(ui.el("agent-card").children[0].textContent, "Close profile", "Close is first in the panel");
});

test("the profile card is a fixed panel, so it adds no height above the fleet rows", async () => {
  const { ui } = await console149();
  const rule = /#agent-card\{([^}]*)\}/.exec(ui.html)?.[1] ?? "";
  assert.match(rule, /position:fixed/);
  assert.match(rule, /max-height:calc\(100vh - \d+px\)/);
  assert.match(rule, /overflow-y:auto/);
});

// Issue #158: keyboard use of the profile panel.
function trackFocus() {
  const state = { active: null };
  Element.prototype.focus = function () {
    this.focused = true;
    state.active = this;
  };
  return state;
}
const key = (target, name = "Escape") => {
  const event = {
    target,
    key: name,
    prevented: false,
    preventDefault() {
      this.prevented = true;
    },
  };
  return event;
};

test("Enter on a row opens the profile panel and moves the focus to Close", async () => {
  const { ui, fleet } = await console149();
  const focus = trackFocus();
  const row = fleet.children[1];
  row.onkeydown({ target: row, key: "Enter", preventDefault() {} });
  const close = ui.el("agent-card").children[0];
  assert.equal(close.textContent, "Close profile");
  assert.equal(focus.active, close, "the focus is on Close");
});

test("a poll redraw of an open panel does not move the focus", async () => {
  const { fleet, poll, set } = await console149();
  const focus = trackFocus();
  fleet.children[1].onclick();
  const search = { tagName: "INPUT", focus() {} };
  focus.active = search;
  set({
    agents: ["alpha", "bravo", "charlie", "delta"].map((id) =>
      agent(id, id === "bravo" ? [{ token_id: "t-2", role: "worker", state: "live" }] : []),
    ),
  });
  await poll();
  assert.equal(focus.active, search, "the poll keeps the focus where the user put it");
});

test("Escape closes the profile panel and puts the focus back on its row", async () => {
  const { ui, fleet } = await console149();
  const focus = trackFocus();
  const row = fleet.children[2];
  row.onkeydown({ target: row, key: "Enter", preventDefault() {} });
  const event = key(focus.active);
  ui.context.document.onkeydown(event);
  assert.equal(ui.el("agent-card").hidden, true, "Escape closes the panel");
  assert.equal(event.prevented, true);
  assert.equal(focus.active, row, "the focus is back on the row that opened the panel");
});

test("Escape in an input or a text area does not close the profile panel", async () => {
  const { ui, fleet } = await console149();
  const focus = trackFocus();
  const row = fleet.children[0];
  row.onclick();
  // The fake page elements have no tag; the real ones are an input (search) and a text area (send form).
  ui.el("search").tagName = "INPUT";
  ui.el("body").tagName = "TEXTAREA";
  for (const field of [ui.el("search"), ui.el("body")]) {
    focus.active = field;
    const event = key(field);
    ui.context.document.onkeydown(event);
    assert.equal(ui.el("agent-card").hidden, false, field.tagName + " keeps Escape");
    assert.equal(event.prevented, false);
    assert.equal(focus.active, field, "the focus stays in the field");
  }
});

test("Escape with no open profile panel does nothing", async () => {
  const { ui, fleet } = await console149();
  const event = key(fleet.children[0]);
  ui.context.document.onkeydown(event);
  assert.equal(event.prevented, false);
  assert.equal(ui.el("agent-card").hidden, true);
});

// Issue #172: follow-ups of the keyboard work.
const fire = (ui, target, name) => {
  const event = key(target, name);
  ui.context.document.onkeydown(event);
  return event;
};

test("Escape clears the g prefix, so g, Escape, f does not jump", async () => {
  const { ui } = await console149();
  let jumped = 0;
  ui.el("section-fleet").scrollIntoView = () => {
    jumped += 1;
  };
  const body = { tagName: "BODY" };
  fire(ui, body, "g");
  fire(ui, body, "Escape");
  fire(ui, body, "f");
  assert.equal(jumped, 0, "no jump after Escape");
  fire(ui, body, "g");
  fire(ui, body, "f");
  assert.equal(jumped, 1, "g then f still jumps");
});

test("/ and g do nothing while the focus is on a button", async () => {
  const { ui } = await console149();
  let jumped = 0,
    focused = 0;
  ui.el("section-fleet").scrollIntoView = () => {
    jumped += 1;
  };
  ui.el("search").focus = () => {
    focused += 1;
  };
  const button = { tagName: "BUTTON" };
  const slash = fire(ui, button, "/");
  fire(ui, button, "g");
  fire(ui, button, "f");
  assert.equal(slash.prevented, false);
  assert.equal(focused, 0, "/ does not focus the search");
  assert.equal(jumped, 0, "g f does not jump");
});

test("a poll that removes the open agent moves the focus from Close to the Fleet heading", async () => {
  const { ui, fleet, poll, set } = await console149();
  const focus = trackFocus();
  fleet.children[1].onclick();
  const close = ui.el("agent-card").children[0];
  ui.context.document.activeElement = close;
  set({ agents: ["alpha", "charlie", "delta"].map((id) => agent(id)) });
  await poll();
  assert.equal(ui.el("agent-card").hidden, true);
  assert.equal(focus.active, ui.el("fleet-heading"), "the focus moves to the Fleet heading");
  assert.equal(ui.el("fleet-heading").tabIndex, -1);
});

test("a poll that removes the open agent leaves the focus alone when it is not on Close", async () => {
  const { ui, fleet, poll, set } = await console149();
  const focus = trackFocus();
  fleet.children[1].onclick();
  const search = { tagName: "INPUT" };
  ui.context.document.activeElement = search;
  focus.active = search;
  set({ agents: ["alpha", "charlie", "delta"].map((id) => agent(id)) });
  await poll();
  assert.equal(focus.active, search);
});
