// Issue #296: a console refresh keeps the scroll position and the focus at the Send form; WHATWG DOM and CSSOM View semantics on local mocks.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser } from "./helpers/web_console_browser.mjs";
import { Element } from "./support/fake_dom.mjs";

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
async function page() {
  let data = {
    viewer: "web-console-ops",
    agents: ["alpha", "bravo"].map(agent),
    leases: [lease(1)],
    messages: [message(1), message(2)],
    last_seq: 2,
    broker_time: NOW,
  };
  let fails = false;
  const snapshot = async () =>
    fails ? { ok: false, status: 503, json: async () => ({}) } : { ok: true, json: async () => structuredClone(data) };
  const ui = await browser({ channels: ["example/repo"], snapshot, writable: true, now: NOW });
  const win = ui.context.window,
    doc = ui.context.document;
  win.scrollBy = (x, y) => {
    win.scrollY += y;
  };
  win.scrollTo = (x, y) => {
    win.scrollY = typeof x === "object" ? x.top : y;
  };
  const focused = [];
  Element.prototype.focus = function (options) {
    focused.push({ node: this, options });
    doc.activeElement = this;
  };
  const layout = () => {
    const boxes = new Map();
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
  set({ messages: [message(1, { from: "web-console-alice", body: "ping" })] });
  await poll();
  const field = () => ui.el("inbox-messages").children[0].children.find((child) => child.tagName === "INPUT");
  const reply = field();
  reply.focus();
  reply.value = "pong";
  reply.oninput();
  // The fake broker ignores ?after=, so the next snapshot holds only the new message.
  set({ messages: [message(2)], last_seq: 2 });
  await poll();
  assert.notEqual(field(), reply, "the inbox is drawn again");
  assert.equal(doc.activeElement, field(), "the focus moves to the new reply field of the same message");
  assert.equal(field().value, "pong");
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
