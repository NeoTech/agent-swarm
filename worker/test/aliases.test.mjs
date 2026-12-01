// Agent aliases from issue #111 and docs/protocol.md; local Miniflare HTTP and WebSocket tests.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, auth, openStream, replay, send, startBroker } from "./support/broker.mjs";

function aliases(mf, method = "GET", body, role = "admin", base = BASE) {
  return mf.dispatchFetch(`${base}/aliases`, {
    method,
    headers: { ...auth(`operator:${role}`), "Content-Type": "application/json" },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
}

test("aliases require admin access, validate input, and audit each change", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  for (const role of ["reader", "sender", "worker", "coordinator"]) {
    assert.equal((await aliases(mf, "POST", { agent_id: "gh-123", name: "Pilot" }, role)).status, 403);
    assert.equal((await aliases(mf, "GET", undefined, role)).status, 403);
  }
  for (const body of [
    { agent_id: "bad/id", name: "Pilot" },
    { agent_id: "gh-123", name: "" },
    { agent_id: "gh-123", name: "a\nline" },
    { agent_id: "gh-123", name: "x".repeat(81) },
    { agent_id: "gh-123", name: "Pilot", role: "admin" },
  ])
    assert.equal((await aliases(mf, "POST", body)).status, 400);
  assert.equal((await aliases(mf, "POST", { agent_id: "gh-123", name: "Pilot" })).status, 200);
  assert.equal(
    (await aliases(mf, "POST", { agent_id: "gh-123.session-1", name: "Override" }, "channel-admin")).status,
    200,
  );
  assert.deepEqual((await (await aliases(mf)).json()).aliases, [
    { agent_id: "gh-123", name: "Pilot" },
    { agent_id: "gh-123.session-1", name: "Override" },
  ]);
  assert.deepEqual(
    (await (await aliases(mf, "GET", undefined, "admin", BASE.replace("Camcraft", "Other"))).json()).aliases,
    [],
  );
  assert.equal((await aliases(mf, "POST", { agent_id: "gh-123.session-1", name: null })).status, 200);
  const audit = await (await mf.dispatchFetch(`${BASE}/audit`, { headers: auth("operator:admin") })).json();
  assert.deepEqual(
    audit.entries.map((e) => e.what),
    ["alias_remove", "alias_set", "alias_set"],
  );
  assert.equal(audit.entries[0].target, "gh-123.session-1");
});

test("base aliases cover sessions in snapshots, presence, replay and live feeds without changing identity", async (t) => {
  const password = randomBytes(32).toString("hex");
  const mf = await startBroker({
    bindings: { COOR_WEB_CONSOLE_VIEW: `viewer:${createHash("sha256").update(password).digest("hex")}` },
  });
  t.after(() => mf.dispose());
  assert.equal((await aliases(mf, "POST", { agent_id: "gh-123", name: "Pilot" })).status, 200);
  const reader = await openStream(mf, { agent: "gh-123.session-1", subscribe: 0 });
  t.after(() => reader.close());
  const sent = await send(mf, { to: "gh-123.session-1", body: "Check status." }, { agent: "gh-123" });
  const saved = await sent.json();
  await reader.until((frames) => frames.some((f) => f.seq === saved.seq));
  for (const message of [reader.messages()[0], (await replay(mf)).body.messages[0]]) {
    assert.equal(message.from, "gh-123");
    assert.equal(message.to, "gh-123.session-1");
    assert.equal(message.from_display_name, "Pilot");
    assert.equal(message.to_display_name, "Pilot (session-1)");
  }
  const presence = await (await mf.dispatchFetch(`${BASE}/presence`, { headers: auth() })).json();
  assert.equal(presence.streams[0].display_name, "Pilot (session-1)");
  const snapshot = await (
    await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console`, {
      headers: { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` },
    })
  ).json();
  assert.equal(snapshot.agents.find((a) => a.agent_id === "gh-123.session-1").display_name, "Pilot (session-1)");
  await aliases(mf, "POST", { agent_id: "gh-123", name: null });
  assert.equal((await replay(mf)).body.messages[0].from_display_name, undefined);
});

test("alias input cannot store generated secrets or bypass authentication", async (t) => {
  const { fakeToken, issueToken, newAdminSecret } = await import("./support/tokens.mjs");
  const secret = newAdminSecret(),
    github = `gho_${randomBytes(32).toString("hex")}`;
  const logs = [];
  const mf = await startBroker({
    devAuth: false,
    bindings: { COOR_ADMIN_SECRET: secret, COOR_GITHUB_CLIENT_SECRET: github },
    stdio(out, err) {
      for (const stream of [out, err]) stream.on("data", (chunk) => logs.push(String(chunk)));
    },
  });
  t.after(() => mf.dispose());
  const admin = await issueToken(mf, secret, "admin", "admin");
  const request = (name, token = admin.token) =>
    mf.dispatchFetch(`${BASE}/aliases`, {
      method: "POST",
      headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
      body: JSON.stringify({ agent_id: "gh-123", name }),
    });
  for (const name of [secret, github, fakeToken()]) {
    const answer = await request(name);
    assert.equal(answer.status, 400);
    assert.ok(!(await answer.text()).includes(name));
  }
  assert.equal((await request("Pilot", fakeToken())).status, 401);
  assert.equal((await request("Pilot", secret)).status, 200);
  assert.equal((await request("Pilot")).status, 200);
  assert.ok(!logs.join("").includes(secret));
  assert.ok(!logs.join("").includes(admin.token));
  assert.ok(!logs.join("").includes(github));
});
