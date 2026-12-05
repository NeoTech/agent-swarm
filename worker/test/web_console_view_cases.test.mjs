// Person bell and reply threads of issues #131 and #227 against the shared cases of issue #314, from WHATWG DOM APIs; all requests use local stubs.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { runInNewContext } from "node:vm";
import { test } from "node:test";
import { browser } from "./helpers/web_console_browser.mjs";

// The TUI tests the same cases (cli/src/console/web_parity_tests.rs): one rule for both consoles.
const shared = JSON.parse(await readFile(new URL("../../schema/console-view-cases.json", import.meta.url), "utf8"));
const full = (message) => ({
  from: "agent",
  to: "all",
  kind: "msg",
  body: "text",
  ts: new Date().toISOString(),
  ...message,
});
const setup = async (messages) => {
  const ui = await browser({
    channels: ["example/repo"],
    writable: true,
    storage: new Map(),
    snapshot: async (path) => {
      const after = Number(new URL(path, "https://localhost").searchParams.get("after"));
      return {
        ok: true,
        json: async () => ({
          viewer: shared.viewer,
          agents: [],
          leases: [],
          messages: messages.filter((message) => message.seq > after),
          last_seq: messages.at(-1).seq,
        }),
      };
    },
  });
  await ui.settle();
  return ui;
};

test("the bell counts the shared cases of the TUI", async () => {
  const ui = await setup(shared.bell.messages.map(full));
  assert.equal(ui.el("bell").textContent, "🔔 " + shared.bell.unread.length);
  // Each case alone, so that two wrong answers cannot hide each other.
  for (const message of shared.bell.messages) {
    const one = await setup([full(message)]);
    const want = shared.bell.unread.includes(message.seq) ? 1 : 0;
    assert.equal(one.el("bell").textContent, "🔔 " + want, JSON.stringify(message));
  }
});

test("the threads agree with the shared cases of the TUI", async () => {
  const ui = await setup(shared.threads.messages.map(full));
  const threads = runInNewContext("messageThreads('').map(thread => thread.map(message => message.seq))", ui.context);
  assert.deepEqual(JSON.parse(JSON.stringify(threads)), shared.threads.threads);
});
