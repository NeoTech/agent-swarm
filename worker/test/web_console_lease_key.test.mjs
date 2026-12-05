// Lease key width checks for issue #305 from W3C CSS Flexbox, CSS Text and WHATWG DOM; all data uses local stubs.
import assert from "node:assert/strict";
import { test } from "node:test";
import { cssRules } from "./helpers/css_rules.mjs";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const now = Date.parse("2026-01-01T12:00:00Z");
const keys = ["issue:5694", "file:build/h1/1"];
const snapshot = {
  agents: [{ agent_id: "h1-mk", role: "worker", last_seen: now - 60_000, client_version: "0.1.5" }],
  leases: keys.map((key) => ({ key, kind: key.split(":")[0], holder: "h1-mk", taken_ms: now - 45 * 60_000 })),
  messages: [],
  last_seq: 0,
  broker_time: now,
  broker: { latest_release: "0.1.6" },
};
const setup = async (writable) => {
  const ui = await browser({
    now,
    writable,
    channels: ["example/repo"],
    snapshot: async (path) => ({
      ok: true,
      json: async () => (path.startsWith("https:") ? { title: "A title", labels: [] } : snapshot),
    }),
  });
  await ui.settle();
  return ui;
};
// The rules of the desktop block, without the phone and default rules.
const desktop = (html) => html.match(/@media\(min-width:701px\)\{\n([\s\S]*?)\n\}/)?.[1] ?? "";
const rule = (css, selector) => {
  const line = css.split("\n").find((item) => item.trim().startsWith(selector + "{"));
  return line ? line.slice(line.indexOf("{") + 1, line.lastIndexOf("}")).split(";") : [];
};

test("a fleet lease key keeps its width on a desktop and does not break between letters", async () => {
  const { html } = await setup(true);
  const key = rule(desktop(html), "#fleet .lease-key");
  // The key does not shrink, so the other parts give way.
  for (const value of ["flex:0 0 auto", "max-width:100%", "white-space:nowrap", "overflow-wrap:normal"])
    assert.ok(key.includes(value), value);
  // A key that is wider than the whole cell is cut with an ellipsis.
  for (const value of ["overflow:hidden", "text-overflow:ellipsis"]) assert.ok(key.includes(value), value);
});

test("a fleet lease line wraps its parts in a narrow cell instead of a key track that shrinks to zero", async () => {
  const { html } = await setup(true);
  const css = desktop(html);
  const line = rule(css, "#fleet .lease-line");
  for (const value of ["display:flex", "flex-wrap:wrap"]) assert.ok(line.includes(value), value);
  assert.ok(rule(css, "#fleet .lease-line>.github-title").includes("flex:1 1 0"));
  assert.ok(rule(css, "#fleet .lease-line>.lease-chips").includes("flex:1 1 0"));
});

test("each lease key of an agent row has the full key as its tooltip", async () => {
  for (const writable of [false, true]) {
    const ui = await setup(writable);
    for (const id of ["fleet", "leases"]) {
      const lines = descendants(ui.el(id), "span").filter((node) => node.className.includes("lease-line"));
      assert.deepEqual(
        lines.map((node) => node.children[0].title),
        keys,
      );
    }
  }
});

test("the page grows when the Version column takes room from the leases", async () => {
  const { html } = await setup(true);
  assert.match(html, /body:has\(#fleet \.version-amber,#fleet \.version-red\)\{max-width:80rem\}/);
});

test("no page width limit can override dashboard mode", async () => {
  const { html } = await setup(true);
  const widths = cssRules(html).filter(
    (item) => /(^|\s)body(:has\(.*\))?$/.test(item.selector) && /(^|;)max-width:/.test(item.body),
  );
  assert.ok(widths.some((item) => item.selector === ":root[data-dashboard] body" && item.body === "max-width:none"));
  // The ID in :has() is more specific than the dashboard rule. Thus such a rule must not match in dashboard mode.
  // A bare "body" rule is less specific than the dashboard rule.
  for (const { selector } of widths) {
    if (selector === "body" || selector === ":root[data-dashboard] body") continue;
    assert.ok(selector.startsWith(":root:not([data-dashboard]) "), selector);
  }
});
