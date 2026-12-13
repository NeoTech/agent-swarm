// Issue #296: a console refresh keeps the scroll position and the focus at the Send form; WHATWG DOM and CSSOM View semantics on local mocks.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser } from "./helpers/web_console_browser.mjs";
import { Element, descendants } from "./support/fake_dom.mjs";

const ROW = 20,
  HEADING = 40,
  SEND = 400,
  FIELD = 200;
const NOW = Date.parse("2026-01-01T12:00:00Z");
const agent = (id) => ({ agent_id: id, role: "worker", owner: "ops", last_seen: new Date(NOW - 120_000).toISOString() });
const message = (seq, extra = {}) => ({
  seq,
  kind: "msg",
  from: "worker-" + seq,
  to: "all",
  body: "note " + seq,
  ts: new Date(NOW - 60_000).toISOString(),
  ...extra,
});
const lease = (n) => ({ key: "issue:" + n, holder: "alpha", taken_ms: NOW - 60_000, expires_ms: NOW + 600_000 });

// A browser without native scroll anchoring (for example a phone): the page is one column of blocks,
// and only the scroll code of the page keeps the user's view in place.
// With `held`, the snapshot answers wait until `release()`: the test sets the layout before the first snapshot.
async function page({ held = false } = {}) {
  let data = {
    viewer: "web-console-ops",
    agents: ["alpha", "bravo"].map(agent),
    leases: [lease(1)],
    messages: [message(1), message(2)],
    last_seq: 2,
    broker_time: NOW,
  };
  let fails = false,
    release = () => {};
  const gate = held ? new Promise((resolve) => (release = resolve)) : null;
  const snapshot = async () => {
    if (gate) await gate;
    return fails
      ? { ok: false, status: 503, json: async () => ({}) }
      : { ok: true, json: async () => structuredClone(data) };
  };
  const ui = await browser({ channels: ["example/repo"], snapshot, writable: true, now: NOW });
  const win = ui.context.window,
    doc = ui.context.document;
  win.scrollBy = (x, y) => {
    win.scrollY += y;
  };
  win.scrollTo = (x, y) => {
    win.scrollY = typeof x === "object" ? x.top : y;
  };
  // A browser ignores focus() on an element that is not in the document: a created node takes the focus
  // only when it is inside a page container.
  const focused = [],
    created = new Set(),
    createElement = doc.createElement;
  doc.createElement = (tag) => {
    const node = createElement(tag);
    created.add(node);
    return node;
  };
  const roots = ["inbox-messages", "toasts", "fleet", "leases", "messages", "agent-card"];
  Element.prototype.focus = function (options) {
    if (created.has(this) && !roots.some((id) => descendants(ui.el(id)).includes(this))) return;
    focused.push({ node: this, options });
    doc.activeElement = this;
  };
  const layout = () => {
    const boxes = new Map();
    boxes.set(ui.el("agent-filter"), { top: 250, bottom: 270 });
    let y = 300 + (ui.el("status").textContent ? ROW : 0) + (ui.el("new-version").hidden ? 0 : ROW);
    for (const id of ["fleet", "leases", "messages"]) {
      const section = ui.el("section-" + id),
        start = y;
      y += HEADING;
      for (const child of ui.el(id).children) {
        if (!section.open) continue;
        boxes.set(child, { top: y, bottom: y + ROW });
        y += ROW;
      }
      boxes.set(section, { top: start, bottom: y });
    }
    boxes.set(ui.el("section-send"), { top: y, bottom: y + SEND });
    boxes.set(ui.el("body"), { top: y + FIELD, bottom: y + FIELD + 100 });
    return boxes;
  };
  Element.prototype.getBoundingClientRect = function () {
    const box = layout().get(this);
    return box ? { top: box.top - win.scrollY, bottom: box.bottom - win.scrollY } : { top: 0, bottom: 0 };
  };
  const poll = async () => {
    ui.intervals.find((timer) => timer.ms === 5000).fn();
    await ui.settle();
  };
  const top = (id) => ui.el(id).getBoundingClientRect().top;
  const scrollToSend = (offset) => {
    win.scrollY += top("section-send") - offset;
  };
  return {
    ui,
    win,
    doc,
    focused,
    poll,
    release: () => release(),
    top,
    scrollToSend,
    grow: () => {
      data = {
        ...data,
        agents: ["alpha", "bravo", "charlie", "delta", "echo"].map(agent),
        leases: [lease(1), lease(2), lease(3)],
        messages: [message(3), message(4), message(5)],
        last_seq: 5,
      };
    },
    fail: () => {
      fails = true;
    },
    set: (next) => {
      data = { ...data, ...next };
    },
  };
}

test("a poll with new agents, leases and messages does not move the Send form on the screen", async () => {
  const { ui, poll, top, scrollToSend, grow } = await page();
  assert.equal(ui.el("section-send").open, true);
  scrollToSend(100);
  grow();
  await poll();
  assert.equal(ui.el("fleet").children.length, 5, "the poll drew the new agents");
  assert.equal(top("section-send"), 100, "the Send form stays where the user scrolled it");
});

// Issue #438 (review of #443): on a tall window the empty Send form of a new page is in the upper half of the
// screen. The first snapshot must not anchor on it: that scrolled the page down and moved Fleet out of view.
test("the first snapshot of a page keeps the top of the page, and a later poll still anchors", async () => {
  const { ui, win, poll, top, scrollToSend, grow, release } = await page({ held: true });
  win.innerHeight = 900;
  assert.equal(ui.el("fleet").children.length, 0, "no snapshot yet");
  assert.ok(top("section-send") < win.innerHeight / 2, "the empty Send form is in the upper half");
  release();
  await ui.settle();
  await ui.settle();
  assert.equal(ui.el("fleet").children.length, 2, "the first snapshot drew the fleet");
  assert.equal(win.scrollY, 0, "the first snapshot does not scroll the page");
  scrollToSend(100);
  grow();
  await poll();
  assert.equal(top("section-send"), 100, "a later poll keeps the Send form where the user scrolled it");
});

test("a poll with new messages while the Messages section is open does not move the Send form", async () => {
  const { ui, poll, top, scrollToSend, grow } = await page();
  ui.el("section-messages").open = true;
  scrollToSend(60);
  grow();
  await poll();
  assert.equal(top("section-send"), 60);
});

test("a failed poll shows its status line without a jump of the Send form", async () => {
  const { ui, poll, top, scrollToSend, fail } = await page();
  scrollToSend(100);
  fail();
  await poll();
  assert.match(ui.el("status").textContent, /Update failed/);
  assert.equal(top("section-send"), 100);
});

test("a poll while the user types keeps the focus, the text and the place of the message field", async () => {
  const { ui, doc, focused, poll, top, scrollToSend, grow } = await page();
  scrollToSend(-150);
  const body = ui.el("body");
  body.focus();
  body.value = "half a message";
  const before = top("body"),
    calls = focused.length;
  grow();
  await poll();
  assert.equal(doc.activeElement, body, "the focus stays in the message field");
  assert.equal(focused.length, calls, "the poll moves the focus nowhere");
  assert.equal(body.value, "half a message", "the poll does not change the draft");
  assert.equal(top("body"), before, "the message field stays at the same screen position");
});

test("a poll keeps the focus and the draft of an inbox reply field", async () => {
  const { ui, doc, poll, set } = await page();
  const ping = (seq) => message(seq, { from: "web-console-alice", body: "ping " + seq });
  set({ messages: [ping(1)] });
  await poll();
  const field = (index = 0) =>
    ui.el("inbox-messages").children[index].children.find((child) => child.tagName === "INPUT");
  const reply = field();
  reply.focus();
  assert.equal(doc.activeElement, reply);
  reply.value = "pong";
  reply.oninput();
  // The fake broker ignores ?after=, so each snapshot holds only the new messages.
  set({ messages: [message(2)], last_seq: 2 });
  await poll();
  assert.equal(field(), reply, "an unchanged inbox keeps its reply field");
  assert.equal(doc.activeElement, reply);
  set({ messages: [ping(3)], last_seq: 3 });
  await poll();
  assert.equal(ui.el("inbox-messages").children.length, 2, "a new person message draws the inbox again");
  assert.notEqual(field(1), reply);
  assert.equal(doc.activeElement, field(1), "the focus moves to the new reply field of the same message");
  assert.equal(field(1).value, "pong");
});

test("a successful inbox reply empties the reply field, so a second Reply press sends no duplicate", async () => {
  const { ui, poll, set } = await page();
  set({ messages: [message(1, { from: "web-console-alice", body: "ping" })] });
  await poll();
  const card = () => ui.el("inbox-messages").children[0];
  const field = () => card().children.find((child) => child.tagName === "INPUT");
  const button = () => card().children.find((child) => child.tagName === "BUTTON" && child.textContent === "Reply");
  const posts = () => ui.requests.filter((request) => request.options?.method === "POST").length;
  field().value = "pong";
  field().oninput();
  // A failed send keeps the text for a retry.
  set({ messages: [], last_seq: 1 });
  const fail = ui.context.fetch;
  ui.context.fetch = async (path, options) =>
    options?.method === "POST" ? { ok: false, status: 503, json: async () => ({}) } : fail(path, options);
  button().onclick();
  await ui.settle();
  assert.equal(field().value, "pong", "a failed reply keeps its text");
  ui.context.fetch = fail;
  button().onclick();
  await ui.settle();
  assert.equal(posts(), 1, "the retry sends the reply");
  assert.equal(field().value, "", "a successful reply empties the reply field");
  assert.equal(field().disabled, false);
  button().onclick();
  await ui.settle();
  await poll();
  assert.equal(posts(), 1, "a second press with an empty field sends nothing");
  assert.equal(field().value, "");
});

test("a focused filter field does not take the place of the visible fleet row as the anchor", async () => {
  const { ui, win, doc, poll, set } = await page();
  const filter = ui.el("agent-filter");
  filter.tagName = "INPUT";
  doc.activeElement = filter;
  // A fleet of twelve rows puts the Send form in the lower half of the screen: the user reads the rows.
  const fleet = ["alpha", "bravo", "c1", "c2", "c3", "c4", "c5", "c6", "c7", "c8", "c9", "c10"];
  set({ agents: fleet.map(agent) });
  await poll();
  win.scrollY = 250;
  assert.ok(ui.el("section-send").getBoundingClientRect().top > win.innerHeight / 2);
  const row = ui.el("fleet").children[1],
    before = row.getBoundingClientRect().top;
  // A new agent with a live lease sorts first, above the visible rows.
  const zulu = { ...agent("zulu"), last_seen: new Date(NOW).toISOString() };
  set({ agents: [...fleet.map(agent), zulu], leases: [lease(1), { ...lease(9), holder: "zulu" }] });
  await poll();
  assert.equal(ui.el("fleet").children[0].title, "zulu");
  const now = ui.el("fleet").children.find((item) => item.title === row.title);
  assert.equal(now.getBoundingClientRect().top, before, "the row that the user reads does not move");
});

test("a failed send shows its status line without a jump of the Send form", async () => {
  const { ui, poll, top, scrollToSend, fail } = await page();
  await poll();
  scrollToSend(100);
  ui.el("to").value = "all";
  ui.el("body").value = "hello";
  fail();
  ui.el("submit").onclick();
  await ui.settle();
  assert.match(ui.el("status").textContent, /Press Send to retry/);
  assert.equal(top("section-send"), 100);
});

test("the header Send link opens the Send form and puts the focus on the message field", async () => {
  const { ui, doc, focused } = await page();
  ui.el("section-send").open = false;
  let prevented = false;
  ui.el("jump-send").onclick({
    preventDefault() {
      prevented = true;
    },
  });
  assert.equal(prevented, true);
  assert.equal(ui.el("section-send").open, true);
  assert.equal(ui.el("section-send").scrolled, true, "the page scrolls to the Send form");
  assert.equal(doc.activeElement, ui.el("body"), "the message field has the focus");
  assert.equal(focused.at(-1).options?.preventScroll, true, "the focus does not stop the scroll to the form");
});
