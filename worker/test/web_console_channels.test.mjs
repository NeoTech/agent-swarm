// Web console discovery access rules per RFC 7617; local Miniflare and generated secrets only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import worker from "../dist/index.js";
import { startBroker } from "./support/broker.mjs";
import { newAdminSecret } from "./support/tokens.mjs";

const origin = "https://localhost";
const route = `${origin}/console/channels`;

async function setup(t, enabled = true, persist) {
  const admin = newAdminSecret();
  const full = randomBytes(32).toString("base64url");
  const view = randomBytes(32).toString("base64url");
  const headers = (user, password) => ({
    Authorization: `Basic ${Buffer.from(`${user}:${password}`).toString("base64")}`,
  });
  const hash = (value) => createHash("sha256").update(value).digest("hex");
  const bindings = {
    COOR_ADMIN_SECRET: admin,
    ...(enabled
      ? { COOR_WEB_CONSOLE_AUTH: `operator:${hash(full)}`, COOR_WEB_CONSOLE_VIEW: `observer:${hash(view)}` }
      : {}),
  };
  const mf = await startBroker({ devAuth: false, bindings, persist });
  let disposed = false;
  const dispose = async () => {
    if (!disposed) {
      disposed = true;
      await mf.dispose();
    }
  };
  t.after(dispose);
  const roles = [headers("operator", full), headers("observer", view)];
  const call = (path, method = "GET", body) =>
    mf.dispatchFetch(`${origin}/v1/channels/${path}`, {
      method,
      headers: { Authorization: `Bearer ${admin}`, "Content-Type": "application/json" },
      ...(body === undefined ? {} : { body: JSON.stringify(body) }),
    });
  return { mf, roles, call, admin, bindings, dispose };
}

test("channel discovery accepts only HTTPS web-console credentials", async (t) => {
  const { mf, roles, admin } = await setup(t);
  for (const headers of [
    {},
    { Authorization: "Basic !!!" },
    { Authorization: `Bearer ${admin}` },
    { Authorization: "Bearer dev:worker" },
  ]) {
    assert.equal((await mf.dispatchFetch(route, { headers })).status, 401);
  }
  for (const headers of roles) {
    const answer = await mf.dispatchFetch(route, { headers });
    assert.equal(answer.status, 200);
    assert.equal(answer.headers.get("Cache-Control"), "no-store");
    assert.deepEqual(await answer.json(), { channels: [] });
    assert.equal((await mf.dispatchFetch(route.replace("https:", "http:"), { headers })).status, 403);
    assert.equal((await mf.dispatchFetch(route, { method: "POST", headers })).status, 405);
    assert.equal((await mf.dispatchFetch(route + "?channel=example/repo", { headers })).status, 400);
  }
  const disabled = await setup(t, false);
  assert.equal((await disabled.mf.dispatchFetch(route, { headers: disabled.roles[0] })).status, 404);
});

test("discovery records successful channel use, sorts names and excludes refused requests", async (t) => {
  const { mf, roles, call } = await setup(t);
  assert.equal((await call("Zulu/Repo/login/config", "PUT", { login: "on" })).status, 200);
  assert.equal((await call("Alpha/Repo/tokens", "POST", { agent: "test-reader", role: "reader" })).status, 201);
  assert.equal((await call("zulu/repo/login/config")).status, 200);
  assert.equal((await call("Refused/Repo/login/config", "PUT", { invalid: true })).status, 400);
  assert.equal((await mf.dispatchFetch(`${origin}/v1/channels/Anonymous/Repo/messages`)).status, 401);
  for (const headers of roles) {
    const answer = await mf.dispatchFetch(route, { headers });
    assert.deepEqual(await answer.json(), { channels: ["alpha/repo", "zulu/repo"] });
  }
  // A web login reads and sends: the channel enters the list when a token uses it (#657).
  const sent = await mf.dispatchFetch(`${origin}/v1/channels/Message/Repo/messages`, {
    method: "POST",
    headers: { ...roles[0], "Content-Type": "application/json" },
    body: JSON.stringify({ to: "worker", body: "Check the build.", nonce: "discovery-send" }),
  });
  assert.equal(sent.status, 201);
  assert.deepEqual(await (await mf.dispatchFetch(route, { headers: roles[1] })).json(), {
    channels: ["alpha/repo", "zulu/repo"],
  });
  assert.equal((await call("message/repo/tokens")).status, 200);
  assert.deepEqual(await (await mf.dispatchFetch(route, { headers: roles[1] })).json(), {
    channels: ["alpha/repo", "message/repo", "zulu/repo"],
  });
});

test("channel directory survives a broker restart", async (t) => {
  const persist = await mkdtemp(join(tmpdir(), "coor-directory-"));
  const { dispose, bindings, roles, call } = await setup(t, true, persist);
  let restarted;
  t.after(async () => {
    await dispose();
    if (restarted) await restarted.dispose();
    await rm(persist, { recursive: true, force: true });
  });
  assert.equal((await call("Example/Persist/login/config", "PUT", { login: "off" })).status, 200);
  await dispose();
  restarted = await startBroker({ devAuth: false, bindings, persist });
  assert.deepEqual(await (await restarted.dispatchFetch(route, { headers: roles[0] })).json(), {
    channels: ["example/persist"],
  });
});

test("valid agent tokens still cannot read the broker-wide channel list", async (t) => {
  const { mf, call } = await setup(t);
  const issued = await call("Example/Private/tokens", "POST", { agent: "test-reader", role: "reader" });
  assert.equal(issued.status, 201);
  const { token } = await issued.json();
  assert.equal((await mf.dispatchFetch(route, { headers: { Authorization: `Bearer ${token}` } })).status, 401);
});

test("directory failure preserves the response of an accepted send and logs a diagnostic", async (t) => {
  const diagnostics = [];
  t.mock.method(console, "error", (...args) => diagnostics.push(args.join(" ")));
  const env = {
    COOR_DEV_AUTH: "insecure-local",
    CHANNEL: {
      idFromName: (name) => name,
      get: (name) => ({
        fetch: async (url) => {
          if (name === "\u0000coor-channel-directory") throw new Error("mock directory failure");
          return url.endsWith("/send")
            ? Response.json({ seq: 1 }, { status: 201 })
            : new Response(null, { status: 204 });
        },
      }),
    },
  };
  const answer = await worker.fetch(
    new Request(`${origin}/v1/channels/Example/Repo/messages`, {
      method: "POST",
      headers: { Authorization: "Bearer dev:test-worker", "Content-Type": "application/json" },
      body: JSON.stringify({ to: "worker", body: "Check the build.", nonce: "directory-failure" }),
    }),
    env,
  );
  assert.equal(answer.status, 201);
  assert.deepEqual(await answer.json(), { seq: 1 });
  assert.deepEqual(diagnostics, ["coor: channel directory write failed"]);
});
