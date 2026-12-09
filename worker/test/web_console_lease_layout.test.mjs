// Lease row checks from issue #133 and WHATWG DOM; all metadata uses local stubs.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const now = Date.parse("2026-01-01T12:00:00Z");
const metadata = {
  title: "A long issue title ".repeat(12),
  labels: ["enhancement", "area:post", "source:agent", "effort:high", "P6", "claimed", "in-review", "blocked"].map(
    (name) => ({ name, color: "abcdef" }),
  ),
};
const snapshot = {
  agents: [{ agent_id: "worker", display_name: "Sarge (sarges_main-1)", role: "worker", last_seen: now - 900000 }],
  leases: [1, 2, 3].map((n) => ({ key: "issue:" + n, holder: "worker", taken_ms: now - n * 7200000 })),
  messages: [],
  last_seq: 0,
  broker_time: now,
};

test("three leases use separate five-part rows with bounded chips and full hover text", async () => {
  for (const writable of [false, true]) {
    const ui = await browser({
      channels: ["example/repo"],
      writable,
      snapshot: async (path) => ({
        ok: true,
        json: async () => (path.startsWith("/console/github/") ? metadata : snapshot),
      }),
    });
    await ui.settle();
    for (const id of ["fleet", "leases"]) {
      const rows = descendants(ui.el(id), "span").filter((node) => node.className.includes("lease-line"));
      assert.equal(rows.length, 3);
      for (const row of rows) {
        assert.equal(row.children.length, 5);
        assert.equal(row.children[1].title, metadata.title);
        const chips = descendants(row, "span").filter((node) => node.className === "github-label");
        assert.deepEqual(
          chips.map((chip) => chip.textContent),
          ["P6", "claimed", "in-review"],
        );
        assert.match(row.title, /effort:high/);
        assert.match(row.title, /blocked/);
        assert.equal(row.children[3].className, "lease-kind");
        assert.match(row.children[4].textContent, /⏳/);
      }
    }
    // The full login adds an Owner column, and the Version cell follows the lease cell.
    assert.equal(ui.el("fleet").children[0].children.at(-2).children.length, 3);
  }
});
