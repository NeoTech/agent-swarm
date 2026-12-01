// Admin help behavior from issue #114, using an isolated WHATWG DOM context and no network.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser } from "./helpers/web_console_browser.mjs";

test("only a full login has admin help and both copy controls", async () => {
  const view = await browser();
  assert.doesNotMatch(view.html, /Admin help|copy-command|copy-format/);
  const copied = [];
  const full = await browser({ writable: true, clipboard: { writeText: async (value) => copied.push(value) } });
  assert.match(full.html, /<summary>Admin help<\/summary>/);
  assert.match(full.html, /operator-runbook.md#web-console-users/);
  assert.match(full.html, /unsalted SHA-256/);
  assert.match(full.html, /web-console:&lt;user&gt;/);
  full.el("copy-command").onclick();
  await full.settle();
  full.el("copy-format").onclick();
  await full.settle();
  assert.equal(
    copied[0],
    "python3 -c 'import getpass, hashlib; print(hashlib.sha256(getpass.getpass().encode()).hexdigest())'",
  );
  assert.equal(copied[1], "user:<hash>");
  assert.match(full.el("copy-status").textContent, /Copied/);
});

test("clipboard failure gives a manual copy instruction", async () => {
  for (const clipboard of [
    undefined,
    {
      writeText: async () => {
        throw new Error("Denied");
      },
    },
  ]) {
    const ui = await browser({ writable: true, clipboard });
    ui.el("copy-command").onclick();
    await ui.settle();
    assert.match(ui.el("copy-status").textContent, /Select and copy/);
  }
});
