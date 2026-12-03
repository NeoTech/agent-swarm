// Tests of the rolling version of NeoTech/agent-swarm#23 in the Worker: the generated module, dist/version.json and the fields of GET /health (version, commit, protocol, deployed_at; no secret). Version form: Semantic Versioning 2.0.0 (semver.org).

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { startBroker } from "./support/broker.mjs";

const ROOT = fileURLToPath(new URL("..", import.meta.url));
/** `<base>` for a tagged commit, or `<base>-dev.<N>+<commit>`. */
const VERSION_FORM = /^\d+\.\d+\.\d+(-dev\.\d+\+([0-9a-f]{7}|unknown))?$/;
const built = JSON.parse(readFileSync(`${ROOT}/dist/version.json`, "utf8"));

async function health(bindings) {
  const mf = await startBroker({ bindings });
  try {
    const res = await mf.dispatchFetch("http://localhost/health");
    assert.equal(res.status, 200);
    return await res.text();
  } finally {
    await mf.dispose();
  }
}

test("the build writes one rolling version into the module and into dist/version.json", () => {
  assert.match(built.version, VERSION_FORM);
  assert.match(built.commit, /^([0-9a-f]{7}|unknown)$/);
  const base = JSON.parse(readFileSync(`${ROOT}/package.json`, "utf8")).version;
  assert.ok(built.version === base || built.version.startsWith(`${base}-dev.`), built.version);
  if (built.version !== base) assert.ok(built.version.endsWith(`+${built.commit}`), built.version);
  const module = readFileSync(`${ROOT}/dist/version.js`, "utf8");
  assert.ok(module.includes(JSON.stringify(built.version)), "dist/version.js has the version of dist/version.json");
  assert.ok(module.includes(JSON.stringify(built.commit)));
});

test("the version follows the git data of the repository", () => {
  let head;
  try {
    head = execFileSync("git", ["rev-parse", "--verify", "HEAD"], {
      cwd: ROOT,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    }).trim();
  } catch {
    // A source archive has no git data: the version says so.
    assert.equal(built.commit, "unknown");
    assert.ok(built.version.endsWith("-dev.0+unknown"), built.version);
    return;
  }
  assert.equal(built.commit, head.slice(0, 7));
});

test("health gives the version, the commit, the protocol and no install time when none is recorded", async () => {
  const body = JSON.parse(await health({}));
  const { last_seq, broker_time, features, ...build } = body;
  assert.equal(last_seq, 0);
  assert.ok(Array.isArray(features) && features.includes("preflight"), "health lists the broker features (#276)");
  assert.ok(Number.isFinite(Date.parse(broker_time)));
  assert.deepEqual(build, {
    ok: true,
    service: "coor",
    protocol: 1,
    version: built.version,
    commit: built.commit,
    deployed_at: null,
  });
});

test("health gives the recorded install time and never a secret or a different binding", async () => {
  const fakeSecret = "FAKE-admin-secret-0123456789abcdef0123456789abcdef";
  const text = await health({
    COOR_DEPLOYED_AT: "2026-11-29T12:34:56Z",
    COOR_ADMIN_SECRET: fakeSecret,
    COOR_VERSION: "9.9.9",
    COOR_PREVIOUS_VERSION_ID: "previous-id-0001",
  });
  const body = JSON.parse(text);
  assert.deepEqual(Object.keys(body).sort(), [
    "broker_time",
    "commit",
    "deployed_at",
    "features",
    "last_seq",
    "ok",
    "protocol",
    "service",
    "version",
  ]);
  assert.equal(body.deployed_at, "2026-11-29T12:34:56Z");
  assert.equal(body.version, built.version, "the version is the one of the modules, not a binding");
  for (const hidden of [fakeSecret, "previous-id-0001", "insecure-local"]) {
    assert.ok(!text.includes(hidden), "health shows a private binding");
  }
});

test("an install time that does not have the UTC form is not shown", async () => {
  for (const bad of ["yesterday", "2026-11-29", "2026-11-29T12:34:56+01:00", "<script>2026-11-29T12:34:56Z"]) {
    const body = JSON.parse(await health({ COOR_DEPLOYED_AT: bad }));
    assert.equal(body.deployed_at, null, bad);
  }
});
