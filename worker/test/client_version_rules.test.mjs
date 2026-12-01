// SemVer validation and storage checks for issue #132, with local SQLite only.
import assert from "node:assert/strict";
import { test } from "node:test";
import { ClientVersions, clientVersion, userAgentVersion } from "../dist/client_versions.js";
import { storage } from "./support/sqlite.mjs";

test("client versions accept bounded SemVer only", () => {
  for (const version of ["0.1.2", "1.10.0", "0.1.2-dev.3+abcdef0", "1.2.3-rc.1+build.2"])
    assert.equal(userAgentVersion(`coor/${version}`), version);
  for (const value of [
    null,
    "",
    "script",
    "coor/v1.2.3",
    "coor/01.2.3",
    "coor/1.2.3-01",
    "coor/1.2.3 trailing",
    "coor/1.2.3+",
    "coor/1.2.3+" + "a".repeat(128),
  ])
    assert.equal(userAgentVersion(value), null);
  assert.equal(clientVersion({ version: "1.2.3" }), null);
});

test("equal client versions cause no storage write and changes persist", () => {
  const store = storage();
  const versions = new ClientVersions(store);
  assert.equal(versions.get("agent"), null);
  assert.equal(versions.seen("agent", "0.1.1"), true);
  store.failOn = "INSERT INTO client_versions";
  assert.equal(versions.seen("agent", "0.1.1"), false);
  assert.equal(store.failOn, "INSERT INTO client_versions");
  store.failOn = null;
  assert.equal(versions.seen("agent", "0.1.2"), true);
  assert.equal(new ClientVersions(store).get("agent"), "0.1.2");
  assert.equal(versions.seen("agent", null), true);
  assert.equal(versions.get("agent"), null);
  assert.equal(versions.seen("agent", null), false);
});
