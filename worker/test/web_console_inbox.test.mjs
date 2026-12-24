// Person inbox browser behavior from WHATWG APIs and issue #131; isolated DOM and generated requests only.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const person = (seq, extra = {}) => ({
  seq,
  kind: "msg",
  from: "web-console:sender",
  to: "all",
  body: "Check the build",
  ts: new Date().toISOString(),
  ...extra,
});
async function setup({ writable = true, storage = new Map(), messages = [person(1)], post, notification } = {}) {
  const sent = [];
  const b = await browser({
    channels: ["example/repo"],
    writable,
    storage,
    notification,
    snapshot: async (path, options) => {
      if (options?.method === "POST") {
        const body = JSON.parse(options.body);
        sent.push(body);
        if (post) await post(body);
        messages.push({ ...body, seq: 100 + sent.length, from: "web-console-operator", ts: new Date().toISOString() });
        return { ok: true, json: async () => messages.at(-1) };
      }
      const after = Number(new URL(path, "https://localhost").searchParams.get("after"));
      return {
        ok: true,
        json: async () => ({
          viewer: "web-console-operator",
          agents: [],
          leases: [],
          messages: messages.filter((m) => m.seq > after),
          last_seq: messages.at(-1)?.seq || 0,
        }),
      };
    },
  });
  return { ...b, sent };
}

test("person messages raise bell, title and persistent toasts; chatter and other recipients do not", async () => {
  const b = await setup({
    messages: [
      person(1),
      person(2, { from: "agent", human: true }),
      person(3, { from: "agent" }),
      person(4, { kind: "lease" }),
      person(5, { to: "other" }),
      person(6, { from: "web-console:operator" }),
    ],
  });
  // Message 2 has human: true from an agent: it does not ring the bell (#232).
  assert.equal(b.el("bell").textContent, "🔔 1");
  assert.equal(b.context.document.title, "(1) coor console");
  assert.equal(b.el("toasts").children.length, 1);
  assert.equal(b.sent.length, 0);
  b.el("bell").onclick();
  assert.equal(b.el("inbox").hidden, true); // Fake DOM does not parse the initial hidden attribute.
  b.el("toasts").children[0].onclick();
  assert.equal(b.el("bell").textContent, "🔔 0");
  assert.equal(b.sent.length, 0);
  const reopened = await setup({
    storage: b.storage,
    messages: [person(1), person(2, { from: "agent", human: true }), person(7)],
  });
  // The read state of message 1 survives a reload; the new message 7 is unread.
  assert.equal(reopened.el("bell").textContent, "🔔 1");
});

test("human: true alone does not ring the bell; console senders, the operator mark and notify do (#232)", async () => {
  const b = await setup({
    messages: [
      person(1, { from: "agent-sender", human: true, body: "spoofed person text" }),
      person(2, { from: "agent-worker", human: true, to: "web-console-operator" }),
      person(3, { from: "web-console-sender", human: true, body: "web login" }),
      person(4, { from: "web-console:sender", body: "legacy web login" }),
      person(5, { from: "gh-123", human: true, operator: { github_id: 123, login: "ExampleUser" }, body: "session" }),
      person(6, { from: "agent-worker", human: true, notify: true, body: "notice" }),
    ],
  });
  assert.equal(b.el("bell").textContent, "🔔 4");
  const toasts = b.el("toasts").children.map((toast) => toast.textContent.split(": ").at(-1));
  assert.deepEqual(toasts, ["notice", "session", "legacy web login", "web login"]);
});

test("an agent message with notify rings the bell; notify on a lease or to another viewer does not", async () => {
  const b = await setup({
    messages: [
      person(1, { from: "fleet-m5", notify: true, body: "Release v0.1.3 is out" }),
      person(2, { from: "fleet-m5", to: "web-console-operator", notify: true }),
      person(3, { from: "fleet-m5", to: "web-console-other", notify: true }),
      person(4, { from: "fleet-m5", kind: "lease", notify: true }),
      person(5, { from: "fleet-m5", notify: false }),
      person(6, { from: "fleet-m5", notify: "true" }),
    ],
  });
  assert.equal(b.el("bell").textContent, "🔔 2");
  const toasts = b.el("toasts").children.map((toast) => toast.textContent);
  assert.ok(
    toasts.some((text) => text.endsWith("Release v0.1.3 is out")),
    toasts.join("|"),
  );
});

test("the inbox treats both console sender forms of the viewer as the viewer", async () => {
  const b = await setup({
    messages: [
      person(1, { from: "web-console-operator", body: "own new" }),
      person(2, { from: "web-console:operator", body: "own legacy" }),
      person(3, { to: "web-console-operator", body: "to new" }),
      person(4, { to: "web-console:operator", body: "to legacy" }),
      person(5, { to: "web-console-other", body: "to other" }),
    ],
  });
  assert.equal(b.el("bell").textContent, "🔔 2");
  const toasts = b.el("toasts").children.map((toast) => toast.textContent.split(": ").at(-1));
  assert.deepEqual(toasts, ["to legacy", "to new"]);
});

test("Seen sends one ack with reply_to; all readers see receipt; viewer has no send button", async () => {
  const b = await setup();
  const seen = descendants(b.el("inbox-messages"), "button").find((node) => node.textContent === "Seen ✓");
  seen.onclick();
  seen.onclick();
  await b.settle();
  assert.equal(b.sent.length, 1);
  assert.equal(b.sent[0].kind, "ack");
  assert.equal(b.sent[0].reply_to, 1);
  assert.equal(b.sent[0].to, "web-console:sender");
  assert.match(b.el("messages").textContent, /seen by web-console-operator/);
  assert.equal(b.el("bell").textContent, "🔔 0");
  const viewer = await setup({ writable: false });
  assert.equal(viewer.el("bell").textContent, "🔔 1");
  assert.ok(!descendants(viewer.el("inbox-messages"), "button").some((node) => node.textContent === "Seen ✓"));
});

test("only sender sees muted not-seen status after thirty minutes", async () => {
  const b = await setup({
    messages: [
      person(1, { from: "web-console:operator", ts: new Date(Date.now() - 31 * 60000).toISOString() }),
      person(2),
      person(3, { from: "web-console-operator", ts: new Date(Date.now() - 31 * 60000).toISOString() }),
    ],
  });
  assert.equal(b.el("messages").textContent.match(/not seen yet/g)?.length, 2);
});

test("Seen blocks channel changes in flight and retry keeps the original nonce", async () => {
  let release;
  let attempts = 0;
  const b = await setup({
    post: async () => {
      if (++attempts === 1) {
        await new Promise((resolve) => {
          release = resolve;
        });
        throw new Error("local mock refusal");
      }
    },
  });
  const seen = descendants(b.el("inbox-messages"), "button").find((node) => node.textContent === "Seen ✓");
  seen.onclick();
  b.el("channel").value = "";
  b.el("other").value = "example/other";
  b.el("load").onclick();
  assert.ok(!b.requests.some((request) => request.path.includes("/example/other/")));
  release();
  await b.settle();
  seen.onclick();
  await b.settle();
  assert.equal(b.sent.length, 2);
  assert.equal(b.sent[0].nonce, b.sent[1].nonce);
  assert.equal(b.sent[0].reply_to, b.sent[1].reply_to);
  assert.equal(b.el("bell").textContent, "🔔 0");
});

test("reply draft survives refresh and sends a threaded text message", async () => {
  const b = await setup();
  const input = descendants(b.el("inbox-messages"), "input")[0];
  input.value = "Build checked";
  input.oninput();
  b.intervals.find((item) => item.ms === 5000).fn();
  await b.settle();
  assert.equal(descendants(b.el("inbox-messages"), "input")[0].value, "Build checked");
  descendants(b.el("inbox-messages"), "button")
    .find((node) => node.textContent === "Reply")
    .onclick();
  await b.settle();
  assert.equal(b.sent[0].kind, "msg");
  assert.equal(b.sent[0].reply_to, 1);
  assert.equal(b.sent[0].body, "Build checked");
});

/** Three unread messages, and the panel closed as on a real page (the fake DOM does not parse the hidden attribute). */
async function threeUnread(options = {}) {
  const messages = [
    person(1, { body: "first" }),
    person(2, { body: "second", to: "web-console-operator" }),
    person(3, { body: "third", to: "web-console:operator" }),
  ];
  const b = await setup({ messages, ...options });
  b.el("inbox").hidden = true;
  const poll = async () => {
    b.intervals.find((item) => item.ms === 5000).fn();
    await b.settle();
  };
  return { ...b, messages, poll };
}

test("the open list replaces the toasts; a message that it showed gets no toast after it closes (#627)", async () => {
  const b = await threeUnread();
  assert.equal(b.el("toasts").children.length, 3);
  b.el("bell").onclick();
  assert.equal(b.el("inbox").hidden, false);
  assert.equal(b.el("toasts").children.length, 0);
  // The list is not a confirmation: the messages stay unread and no ack is sent.
  assert.equal(b.el("bell").textContent, "🔔 3");
  b.messages.push(person(4, { body: "during" }));
  await b.poll();
  assert.equal(b.el("bell").textContent, "🔔 4");
  assert.equal(b.el("toasts").children.length, 0);
  b.el("bell").onclick();
  assert.equal(b.el("inbox").hidden, true);
  assert.equal(b.el("toasts").children.length, 0);
  b.messages.push(person(5, { body: "after" }));
  await b.poll();
  assert.deepEqual(
    b.el("toasts").children.map((toast) => toast.textContent.split(": ").at(-1)),
    ["after"],
  );
  assert.equal(b.sent.length, 0);
});

test("a message that is marked as seen has no toast, also when a different browser marked it (#627)", async () => {
  const b = await threeUnread();
  const seen = descendants(b.el("inbox-messages"), "button").filter((node) => node.textContent === "Seen ✓");
  seen.at(-1).onclick();
  await b.settle();
  const toasts = () => b.el("toasts").children.map((toast) => toast.textContent.split(": ").at(-1));
  assert.deepEqual(toasts(), ["third", "second"]);
  b.messages.push(person(200, { kind: "ack", body: "", from: "web-console-operator", reply_to: 2 }));
  // The ack of a different person does not remove the toast of this person.
  b.messages.push(person(201, { kind: "ack", body: "", from: "web-console-other", reply_to: 3 }));
  await b.poll();
  assert.deepEqual(toasts(), ["third"]);
});

test("each card says if the message is to you or to everyone (#627)", async () => {
  const b = await threeUnread();
  const cards = descendants(b.el("inbox-messages"), "article").map((card) => card.textContent);
  assert.equal(cards.length, 3);
  assert.match(cards[0], / · to you · /);
  assert.match(cards[1], / · to you · /);
  assert.match(cards[2], / · to everyone · /);
});

test("Seen, all confirms each unread message one time and clears the bell (#627)", async () => {
  const b = await threeUnread();
  assert.equal(b.el("seen-all").disabled, false);
  b.el("seen-all").onclick();
  b.el("seen-all").onclick();
  await b.settle();
  await b.settle();
  assert.deepEqual(
    b.sent.map((body) => [body.kind, body.reply_to, body.to, body.body]),
    [1, 2, 3].map((seq) => ["ack", seq, "web-console:sender", ""]),
  );
  assert.equal(b.el("bell").textContent, "🔔 0");
  assert.equal(b.el("toasts").children.length, 0);
  assert.equal(b.el("seen-all").disabled, true);
  const seen = descendants(b.el("inbox-messages"), "button").filter((node) => node.textContent === "Seen ✓");
  assert.deepEqual(
    seen.map((node) => node.disabled),
    [true, true, true],
  );
});

test("Seen, all stops at a refusal, keeps the messages before it, and the next press continues (#627)", async () => {
  let refuse = true;
  const b = await threeUnread({
    post: async (body) => {
      if (refuse && body.reply_to === 2) throw new Error("local mock refusal");
    },
  });
  b.el("seen-all").onclick();
  await b.settle();
  assert.deepEqual(
    b.sent.map((body) => body.reply_to),
    [1, 2],
  );
  assert.equal(b.el("bell").textContent, "🔔 2");
  assert.equal(b.el("seen-all").disabled, false);
  assert.match(b.el("status").textContent, /local mock refusal\. 1 of 3 messages are seen/);
  refuse = false;
  b.el("seen-all").onclick();
  await b.settle();
  await b.settle();
  assert.deepEqual(
    b.sent.map((body) => body.reply_to),
    [1, 2, 2, 3],
  );
  assert.equal(b.el("bell").textContent, "🔔 0");
});

test("Seen, all of a login that cannot send clears the bell in this browser and sends nothing (#627)", async () => {
  const b = await threeUnread({ writable: false });
  b.el("seen-all").onclick();
  await b.settle();
  assert.equal(b.sent.length, 0);
  assert.equal(b.el("bell").textContent, "🔔 0");
  assert.equal(b.el("toasts").children.length, 0);
  assert.equal(b.el("seen-all").disabled, true);
});

test("browser notifications remain off until the permission button is pressed", async () => {
  let requested = 0;
  const notices = [];
  class Notification {
    static permission = "granted";
    static async requestPermission() {
      requested++;
      return "granted";
    }
    constructor(title, options) {
      notices.push({ title, options });
    }
  }
  const messages = [person(1)];
  const b = await setup({ notification: Notification, messages });
  assert.equal(requested, 0);
  assert.equal(notices.length, 0);
  b.el("notifications").onclick();
  await b.settle();
  assert.equal(requested, 1);
  messages.push(person(2));
  b.intervals.find((item) => item.ms === 5000).fn();
  await b.settle();
  assert.equal(notices.length, 1);
  assert.equal(notices[0].title, "coor console");
});
