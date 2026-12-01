// Display-name behavior from issue #111 with SQLite fixtures; the web fleet check is in web_console_view.test.mjs.
import assert from "node:assert/strict";
import { test } from "node:test";
import { Aliases } from "../dist/aliases.js";
import { AuditLog } from "../dist/audit.js";
import { storage } from "./support/sqlite.mjs";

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
