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

test("owner help button opens the owner help panel on the writable console only (#151)", () => {
  const roles = JSON.parse(readFileSync(new URL("../src/console_help.json", import.meta.url), "utf8"));
  assert.equal(roles.filter((line) => line.startsWith("Owner:")).length, 4);
  const html = webConsolePage(true);
  assert.match(
    html,
    /<th class="col-owner">Owner <button id="owner-help" aria-label="Owner help" aria-controls="owner-help-panel" aria-expanded="false">ⓘ<\/button><\/th>/,
  );
  assert.match(html, /<section id="owner-help-panel"[^>]*hidden/);
  assert.match(html, /<code>coor admin profile set AGENT --owner LOGIN<\/code>/);
  assert.match(html, /<code>coor admin profile show AGENT<\/code>/);
  assert.match(html, /el\('owner-help'\)\.onclick/);
  assert.doesNotMatch(webConsolePage(false), /owner-help/);
});
