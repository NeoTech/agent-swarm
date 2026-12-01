// Display-name and service-filter behavior from issue #111; WHATWG DOM simulation and SQLite fixtures.
import assert from "node:assert/strict";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import { Aliases } from "../dist/aliases.js";
import { AuditLog } from "../dist/audit.js";
import { webConsolePage } from "../dist/web_console_page.js";
import { storage } from "./support/sqlite.mjs";

test("web fleet hides service roles and shows names, hover IDs and agent inspection", () => {
  const elements = new Map();
  const node = () => ({
    children: [],
    checked: false,
    textContent: "",
    append(child) {
      this.children.push(child);
    },
    replaceChildren() {
      this.children = [];
    },
  });
  const document = {
    getElementById(id) {
      if (!elements.has(id)) elements.set(id, node());
      return elements.get(id);
    },
    createElement: node,
  };
  const snapshot = {
    agents: [
      { agent_id: "gh-123.session", role: "worker" },
      { agent_id: "service", role: "reader" },
      { agent_id: "metrics", role: "admin" },
      { agent_id: "owner", role: "channel-admin" },
    ],
    aliases: [{ agent_id: "gh-123", name: "Pilot <script>" }],
    leases: [],
  };
  const script = webConsolePage(false).match(/<script>([\s\S]*)<\/script>/)[1];
  runInNewContext(script + `\nsnapshot = fixture; render();`, { document, fixture: snapshot, setInterval() {} });
  const fleet = elements.get("fleet");
  assert.equal(fleet.children.length, 2);
  assert.equal(fleet.children[0].children[0].textContent, "Pilot <script> (session)");
  assert.equal(fleet.children[0].title, "gh-123.session");
  fleet.children[0].onclick();
  assert.match(elements.get("status").textContent, /Agent ID: gh-123.session/);
  elements.get("services").checked = true;
  elements.get("services").onchange();
  assert.equal(fleet.children.length, 4);
  elements.get("services").checked = false;
  elements.get("services").onchange();
  assert.equal(fleet.children.length, 2);
});

test("aliases survive desk recreation, exact names override base names, and storage failure rolls back", () => {
  const store = storage(),
    aliases = new Aliases(store),
    audit = new AuditLog(store);
  const set = (agent_id, name) => aliases.serve("POST", { agent_id, name }, "test-admin", 1000, audit);
  assert.equal(set("gh-123", "Pilot").status, 200);
  assert.equal(set("gh-123.session", "Session").status, 200);
  assert.equal(new Aliases(store).name("gh-123.session"), "Session");
  assert.equal(aliases.name("gh-123.other.part"), "Pilot (other.part)");
  assert.equal(aliases.name("gh-1234.session"), undefined);
  store.failOn = "INSERT INTO audit_entries";
  assert.throws(() => set("gh-123", "Changed"));
  assert.equal(aliases.name("gh-123"), "Pilot");
  for (let i = 0; i < 510; i++) store.sql.exec("INSERT INTO agent_aliases VALUES (?, ?)", `other-${i}`, "Worker");
  assert.equal(set("gh-123.new", "New session").status, 409);
  assert.equal(set("gh-123.session", "Updated").status, 200);
  assert.equal(set("gh-123.session", null).status, 200);
  assert.equal(aliases.name("gh-123.session"), "Pilot (session)");
});
