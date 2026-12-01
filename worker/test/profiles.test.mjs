// Agent profile HTTP and privacy checks per issue #119; local workerd and generated credentials only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, auth, heartbeat, send, startBroker, take } from "./support/broker.mjs";
import { issueToken, newAdminSecret } from "./support/tokens.mjs";

const channel = BASE.replace("http:", "https:");
const basic = (user, password) => ({ Authorization: `Basic ${Buffer.from(`${user}:${password}`).toString("base64")}` });
const hash = (user, password) => `${user}:${createHash("sha256").update(password).digest("hex")}`;
const call = (mf, path, body, headers = auth("operator:admin")) =>
  mf.dispatchFetch(`${channel}/${path}`, {
    method: body === undefined ? "GET" : "POST",
    headers: { ...headers, "Content-Type": "application/json" },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });

test("admin profiles are private at the Worker boundary and cannot change access", async (t) => {
  const full = randomBytes(32).toString("hex"),
    view = randomBytes(32).toString("hex");
  const mf = await startBroker({
    bindings: { COOR_WEB_CONSOLE_AUTH: hash("admin", full), COOR_WEB_CONSOLE_VIEW: hash("viewer", view) },
  });
  t.after(() => mf.dispose());
  assert.equal(
    (
      await call(mf, "profiles", {
        agent_id: "worker-one",
        name: "Pilot",
        owner: "ExampleUser",
        contact: "private@example.invalid",
        purpose: "Build checks",
        groups: ["fleet"],
      })
    ).status,
    200,
  );
  await send(mf, { to: "all", body: "Status" }, { agent: "worker-one" });
  const lease = await take(mf, "worker-one", { key: "issue:119", kind: "work", modules: [] });
  assert.equal(lease.status, 201);
  assert.equal((await heartbeat(mf, "worker-one")).status, 200);
  const admin = await (await call(mf, "console", undefined, basic("admin", full))).json();
  const agent = admin.agents.find((a) => a.agent_id === "worker-one");
  // Heartbeats update Last seen only; they add no activity event (docs/console.md).
  assert.ok(!agent.events.some((e) => e.event.includes("heartbeat")), JSON.stringify(agent.events));
  assert.ok(!admin.activity.some((e) => e.event.includes("heartbeat")));
  assert.equal(agent.owner, "exampleuser");
  assert.equal(agent.contact, "private@example.invalid");
  assert.equal(agent.display_name, "Pilot");
  // Profile groups stay apart from the inbox groups that delivery uses (#120).
  assert.deepEqual(agent.profile_groups, ["fleet"]);
  assert.deepEqual(agent.groups, []);
  assert.ok(agent.events.length >= 2);
  assert.equal(agent.live_leases[0].key, "issue:119");
  const viewer = await (await call(mf, "console", undefined, basic("viewer", view))).json();
  const publicAgent = viewer.agents.find((a) => a.agent_id === "worker-one");
  for (const key of ["owner", "contact", "purpose", "profile_groups", "tokens", "events", "live_leases"])
    assert.equal(Object.hasOwn(publicAgent, key), false, key);
  assert.ok(!JSON.stringify(viewer).includes("private@example.invalid"));
  function noPrivateFields(value) {
    if (value === null || typeof value !== "object") return;
    for (const [key, nested] of Object.entries(value)) {
      assert.ok(
        !["owner", "contact", "purpose", "token_id", "issued_by", "issued_at", "tokens", "profile_groups"].includes(
          key,
        ),
        key,
      );
      noPrivateFields(nested);
    }
  }
  noPrivateFields(viewer);
  for (const headers of [basic("admin", full), basic("viewer", view)])
    assert.equal((await call(mf, "profiles", { agent_id: "worker-one", purpose: "Changed" }, headers)).status, 403);
  for (const role of ["reader", "worker", "coordinator"])
    assert.equal((await call(mf, "profiles", undefined, auth(`other:${role}`))).status, 403);
  const shown = await (await call(mf, "profiles?agent_id=worker-one")).json();
  assert.equal(shown.profiles[0].purpose, "Build checks");
  assert.equal((await call(mf, "profiles", { agent_id: "worker-one", role: "admin" })).status, 400);
});

test("profiles reject invalid fields and secrets without echo or storage", async (t) => {
  const secret = newAdminSecret();
  const mf = await startBroker({ devAuth: false, bindings: { COOR_ADMIN_SECRET: secret } });
  t.after(() => mf.dispose());
  const headers = { Authorization: `Bearer ${secret}` };
  for (const body of [
    { agent_id: "worker", purpose: secret },
    { agent_id: "worker", purpose: "x\nline" },
    { agent_id: "worker", contact: "x".repeat(257) },
    { agent_id: "worker", owner: "bad/login" },
    { agent_id: "worker", groups: ["Bad Group"] },
    { agent_id: "worker", purpose: "ok", extra: true },
  ]) {
    const response = await call(mf, "profiles", body, headers);
    assert.equal(response.status, 400);
    assert.ok(!(await response.text()).includes(secret));
  }
  const issued = await issueToken(mf, secret, "worker", "worker", { owner: "ExampleUser" });
  const profile = await (await call(mf, "profiles?agent_id=worker", undefined, headers)).json();
  assert.equal(profile.profiles[0].owner, "exampleuser");
  assert.equal(profile.profiles[0].tokens[0].token_id, issued.token_id);
  assert.ok(!JSON.stringify(profile).includes(issued.token));
  assert.equal(
    (await call(mf, "profile", { agent_id: "worker", purpose: "spoof" }, { Authorization: `Bearer ${issued.token}` }))
      .status,
    403,
  );
});

test("verified GitHub owners can edit only contact and purpose of their agents", async (t) => {
  const { Response } = await import("miniflare");
  const secret = newAdminSecret(),
    github = `gho_${randomBytes(32).toString("hex")}`;
  const mf = await startBroker({
    devAuth: false,
    bindings: {
      COOR_ADMIN_SECRET: secret,
      COOR_GITHUB_CLIENT_ID: "testclient",
      COOR_GITHUB_CLIENT_SECRET: randomBytes(32).toString("hex"),
    },
    outboundService: async (request) => {
      if (new URL(request.url).pathname.includes("/applications/"))
        return Response.json({ user: { login: "ExampleUser", id: 123 } });
      return Response.json({ full_name: "neotech/camcraft", private: false, permissions: { pull: true, push: true } });
    },
  });
  t.after(() => mf.dispose());
  const admin = { Authorization: `Bearer ${secret}` };
  await mf.dispatchFetch(`${channel}/login/config`, {
    method: "PUT",
    headers: { ...admin, "Content-Type": "application/json" },
    body: JSON.stringify({ login: "on" }),
  });
  const loggedIn = await call(mf, "login", { role: "worker", agent: "builder" }, { Authorization: `Bearer ${github}` });
  assert.equal(loggedIn.status, 201);
  const token = (await loggedIn.json()).token,
    owner = { Authorization: `Bearer ${token}` };
  const profiles = await (await call(mf, "profiles?agent_id=gh-123.builder", undefined, admin)).json();
  assert.equal(profiles.profiles[0].owner, "exampleuser");
  assert.equal(
    (
      await call(
        mf,
        "profile",
        { agent_id: "gh-123.builder", contact: "builder@example.invalid", purpose: "Build checks" },
        owner,
      )
    ).status,
    200,
  );
  await call(mf, "profiles", { agent_id: "manual", owner: "ExampleUser" }, admin);
  assert.equal((await call(mf, "profile", { agent_id: "manual", purpose: "Owned manual agent" }, owner)).status, 200);
  await call(mf, "profiles", { agent_id: "other", owner: "SomeoneElse" }, admin);
  assert.equal((await call(mf, "profile", { agent_id: "other", purpose: "Not mine" }, owner)).status, 403);
  for (const change of [{ owner: "ExampleUser" }, { name: "Other" }, { groups: ["admin"] }, { role: "admin" }])
    assert.ok((await call(mf, "profile", { agent_id: "gh-123.builder", ...change }, owner)).status >= 400);
  const auditToken = await issueToken(mf, secret, "auditor", "admin");
  const audit = await (await call(mf, "audit", undefined, { Authorization: `Bearer ${auditToken.token}` })).json();
  assert.ok(audit.entries.some((e) => e.what === "profile_set" && e.target === "gh-123.builder"));
  assert.ok(!JSON.stringify(audit).includes("builder@example.invalid"));
  const identity = await (await call(mf, "identity", undefined, owner)).json();
  assert.equal(identity.role, "worker");
  const saved = await call(mf, "profile", { agent_id: "gh-123.builder", purpose: "Updated" }, owner);
  assert.deepEqual(await saved.json(), { agent_id: "gh-123.builder" });
  assert.ok(audit.entries.some((e) => e.what === "profile_set" && e.target === "gh-123.builder" && e.why === "owner"));
  assert.ok(audit.entries.some((e) => e.what === "profile_set" && e.target === "auditor") === false);
});
