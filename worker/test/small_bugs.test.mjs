// Small broker defects of issue #652: the snapshot lease fields, the case of a password hash, the text of a refused method and the release version; local Miniflare with generated credentials only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, auth, next, startBroker, take } from "./support/broker.mjs";

async function setup(t, { hash = (text) => text, ...options } = {}) {
  const password = randomBytes(32).toString("base64url");
  const digest = createHash("sha256").update(password).digest("hex");
  const mf = await startBroker({ bindings: { COOR_WEB_CONSOLE_VIEW: `viewer:${hash(digest)}` }, ...options });
  t.after(() => mf.dispose());
  const headers = { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` };
  return { mf, snapshot: () => mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console`, { headers }) };
}

test("a snapshot lease has its modules as a list and no retry key of the dispatcher", async (t) => {
  const { mf, snapshot } = await setup(t);
  const taken = await take(mf, "worker-one", { key: "issue:7", kind: "work", modules: ["cli/src", "docs"] });
  assert.equal(taken.status, 201, JSON.stringify(taken.body));
  const picked = await next(mf, "worker-two", { candidates: [{ issue: 8, lane: "bug" }], nonce: "retry-key-0001" });
  assert.equal(picked.status, 201, JSON.stringify(picked.body));
  const text = await (await snapshot()).text();
  const { leases } = JSON.parse(text);
  assert.deepEqual(
    leases.map((lease) => [lease.key, lease.modules]),
    [
      ["issue:7", ["cli/src", "docs"]],
      ["issue:8", []],
    ],
  );
  // An exact list: a new column of the table gets into the answer only with a change here.
  const fields = "branch expires_ms hard_ms holder key kind lane lease_id modules pr start_ms taken_ms";
  for (const lease of leases) assert.equal(Object.keys(lease).sort().join(" "), fields);
  assert.ok(!text.includes("retry-key-0001"));
});

test("a password hash with upper-case hex digits matches", async (t) => {
  const { snapshot } = await setup(t, { hash: (digest) => digest.toUpperCase() });
  assert.equal((await snapshot()).status, 200);
});

test("a refused method of the profile routes names the methods that the route takes", async (t) => {
  const { mf } = await setup(t);
  const put = async (path) => {
    const answer = await mf.dispatchFetch(`${BASE}/${path}`, { method: "PUT", headers: auth("worker-one") });
    return [answer.status, (await answer.json()).error.message];
  };
  assert.deepEqual(await put("profile"), [405, "profile needs POST"]);
  assert.deepEqual(await put("profiles"), [405, "profiles needs GET, POST or DELETE"]);
});

// A checkout of a release tag has this version. The answer must not depend on the git tags of the checkout.
test("a release broker reports its own version and makes no release lookup", async (t) => {
  let lookups = 0;
  const { snapshot } = await setup(t, {
    version: "0.1.1",
    releases: () => {
      lookups++;
      return new Response(null, { status: 503 });
    },
  });
  const { broker } = await (await snapshot()).json();
  assert.equal(broker.version, "0.1.1");
  assert.equal(broker.latest_release, "0.1.1");
  assert.equal(lookups, 0);
});
