// Shared web and TUI role-help contract from docs/console.md; no network or credentials.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { webConsolePage } from "../dist/web_console_page.js";

test("both web console access levels include the shared generic role help", () => {
  const roles = JSON.parse(readFileSync(new URL("../src/console_help.json", import.meta.url), "utf8"));
  for (const writable of [false, true]) {
    const html = webConsolePage(writable);
    for (const role of roles) assert.ok(html.includes(role), `missing shared help: ${role}`);
  }
});
