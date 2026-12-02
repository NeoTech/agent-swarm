// Test support check: waitForLog returns only when the matching log line is complete (NeoTech/agent-swarm#234). Node.js only.
import assert from "node:assert/strict";
import { test } from "node:test";
import { waitForLog } from "./support/wait.mjs";

test("waitForLog waits for the newline of the matching line", async () => {
  let output = 'coor: audit {"what":"kill_switch"';
  setTimeout(() => (output += ',"why":"x","when":"2026-12-01T00:00:00.000Z"}'), 60);
  setTimeout(() => (output += "\n"), 120);
  const started = Date.now();
  const text = await waitForLog(() => output, '"what":"kill_switch"', "the audit line");
  assert.ok(text.endsWith("\n"), "the line is complete");
  assert.ok(text.includes('"when":"2026-12-01'), "the trailing fields are there");
  assert.ok(Date.now() - started >= 100, "it did not return at the mid-line match");
});

test("waitForLog with a RegExp, also with a global flag, waits for the newline", async () => {
  let output = "a line\nstart 2026-12-01T00:00:00.000Z";
  setTimeout(() => (output += '"\nnext'), 80);
  const text = await waitForLog(() => output, /start \d{4}-\d\d-\d\dT[\d:.]+Z/g, "the line");
  assert.ok(text.includes('Z"\n'));
});

test("waitForLog accepts a match that ends with the newline of the last line", async () => {
  const output = 'a line\ncoor: audit {"what":"kill_switch"}\n';
  for (const expected of ['"kill_switch"}\n', /"kill_switch"\}\n/]) {
    const text = await waitForLog(() => output, expected, "the last line", { timeoutMs: 200 });
    assert.equal(text, output, String(expected));
  }
});
