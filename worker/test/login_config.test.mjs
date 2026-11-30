// Authenticated login policy reads and changes in local Miniflare, from docs/protocol.md section 17.

import assert from "node:assert/strict";
import { test } from "node:test";

import { BASE, startBroker } from "./support/broker.mjs";
import { issueToken, newAdminSecret } from "./support/tokens.mjs";

const channel = BASE.replace("http:", "https:");

test("login config reads require an administrator and do not change channel policy", async (t) => {
  const secret = newAdminSecret();
  const mf = await startBroker({ devAuth: false, bindings: { COOR_ADMIN_SECRET: secret } });
  t.after(() => mf.dispose());
  const worker = await issueToken(mf, secret, "worker-one", "worker");
  const admin = await issueToken(mf, secret, "admin-one", "channel-admin");
  const config = (method, bearer = secret, body, base = channel, query = "") =>
    mf.dispatchFetch(`${base}/login/config${query}`, {
      method,
      headers: {
        ...(bearer === null ? {} : { Authorization: `Bearer ${bearer}` }),
        "Content-Type": "application/json",
      },
      ...(body === undefined ? {} : { body: JSON.stringify(body) }),
    });
  const saved = async (expected, bearer = secret) => {
    const response = await config("GET", bearer);
    assert.equal(response.status, 200);
    assert.deepEqual(await response.json(), { login: expected });
  };
  await saved("off");
  assert.equal((await config("GET", null)).status, 401);
  assert.equal((await config("GET", worker.token)).status, 403);
  await saved("off", admin.token);
  assert.equal((await config("PUT", admin.token, { login: "on" })).status, 200);
  await saved("on");
  await saved("on", admin.token);
  assert.equal(
    (await config("GET", admin.token, undefined, "https://localhost/v1/channels/example/other")).status,
    401,
  );
  assert.equal((await config("GET", secret, undefined, channel, "?login=off")).status, 400);
  assert.equal((await config("POST", secret, { login: "off" })).status, 405);
  assert.equal((await config("DELETE")).status, 405);
  assert.equal((await config("PUT", secret, { login: "off", extra: true })).status, 400);
  await saved("on");
  assert.equal((await config("PUT", secret, { login: "off" })).status, 200);
  await saved("off");
});
