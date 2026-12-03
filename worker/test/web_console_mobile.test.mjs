// Phone console behavior from WHATWG details, select and DOM APIs; all requests use local mocks.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browser, descendants } from "./helpers/web_console_browser.mjs";

const now = Date.parse("2026-01-01T12:00:00Z");
const snapshot = async () => ({
  ok: true,
  json: async () => ({
    agents: [
      { agent_id: "alpha", role: "worker", last_seen: "2026-01-01T11:00:00Z" },
      { agent_id: "zulu", role: "worker", last_seen: "2026-01-01T10:00:00Z" },
    ],
    leases: [{ key: "issue:123", holder: "alpha", taken_ms: now - 14_400_000, expires_ms: now + 60_000 }],
    messages: [],
    last_seq: 0,
    broker_time: now,
  }),
});

test("phone sort shares the saved table order and accepts only known choices", async () => {
  const ui = await browser({ channels: ["example/repo"], snapshot });
  const names = () => ui.el("fleet").children.map((row) => row.children[0].textContent);
  ui.el("mobile-sort").value = "agent:desc";
  ui.el("mobile-sort").onchange();
  assert.deepEqual(names(), ["zulu", "alpha"]);
  assert.equal(JSON.parse(ui.storage.get("coor.console.view")).direction, "desc");
  ui.el("sort-last_seen").onclick();
  assert.equal(ui.el("mobile-sort").value, "last_seen:asc");
  ui.el("mobile-sort").value = "invalid:desc";
  ui.el("mobile-sort").onchange();
  assert.equal(ui.el("mobile-sort").value, "last_seen:asc");
});

test("phone fleet labels, tap time details and lease expansion survive refresh", async () => {
  const ui = await browser({ channels: ["example/repo"], snapshot });
  const row = ui.el("fleet").children[0];
  assert.equal(row.children[1].getAttribute("data-label"), "Role");
  assert.equal(row.children[2].getAttribute("data-label"), "Last seen");
  assert.match(
    descendants(row, "span")
      .map((node) => node.className)
      .join(),
    /lease-age-red/,
  );
  const time = descendants(row, "time")[0];
  time.onclick({ stopPropagation() {} });
  assert.match(ui.el("status").textContent, /2026-01-01T11:00:00.000Z/);
  const lease = ui.el("leases").children[0];
  assert.equal(lease.tagName, "DETAILS");
  assert.match(descendants(lease, "summary")[0].textContent, /issue:123.*4h 0m/);
  lease.open = true;
  await ui.context.refresh();
  assert.equal(ui.el("leases").children[0].open, true);
  assert.match(ui.el("leases").textContent, /alpha/);
});

test("phone fleet labels follow the owner column of the full login", async () => {
  const ui = await browser({ channels: ["example/repo"], snapshot, writable: true });
  const labels = ui.el("fleet").children[0].children.map((cell) => cell.getAttribute("data-label"));
  assert.deepEqual(labels, ["Agent", "Owner", "Role", "Last seen", "Status", "Doing", "Live leases", "Version"]);
});
