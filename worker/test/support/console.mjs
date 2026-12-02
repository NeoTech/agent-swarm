// Test support: a broker with GitHub console login and a fake GitHub API (GitHub OAuth REST docs); local Miniflare only, no Cloudflare account and no network.

import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { Response } from "miniflare";
import { BASE, startBroker } from "./broker.mjs";
import { newAdminSecret } from "./tokens.mjs";

export const channel = BASE.replace("http:", "https:");
const random = () => randomBytes(32).toString("hex");

/** Start the broker. `lines` collects each line that the Worker writes. `permission` sets the GitHub permissions. */
export async function setup(t) {
  const secret = newAdminSecret();
  const appSecret = random();
  const githubToken = `gho_${random()}`;
  const lines = [];
  let permissions = { pull: true, push: true, admin: true, maintain: true };
  const mf = await startBroker({
    devAuth: false,
    bindings: {
      COOR_ADMIN_SECRET: secret,
      COOR_GITHUB_CLIENT_ID: "testclient",
      COOR_GITHUB_CLIENT_SECRET: appSecret,
    },
    stdio: (out, err) => {
      for (const stream of [out, err]) stream.on("data", (chunk) => lines.push(String(chunk)));
    },
    outboundService: async (req) => {
      const url = new URL(req.url);
      assert.equal(url.origin, "https://api.github.com");
      if (url.pathname === "/applications/testclient/token") {
        const body = await req.json();
        if (body.access_token !== githubToken) return new Response(null, { status: 404 });
        return Response.json({ user: { login: "ExampleUser", id: 123 } });
      }
      assert.equal(url.pathname, "/repos/neotech/camcraft");
      assert.ok(req.headers.get("Authorization") === `Bearer ${githubToken}`);
      return Response.json({ full_name: "NeoTech/Camcraft", private: false, permissions });
    },
  });
  t.after(() => mf.dispose());
  const call = (path, token, body, method) =>
    mf.dispatchFetch(`${channel}/${path}`, {
      method: method ?? (body === undefined ? "GET" : "POST"),
      headers: {
        ...(token === undefined ? {} : { Authorization: `Bearer ${token}` }),
        ...(body === undefined ? {} : { "Content-Type": "application/json" }),
      },
      ...(body === undefined ? {} : { body: typeof body === "string" ? body : JSON.stringify(body) }),
    });
  const enabled = await mf.dispatchFetch(`${channel}/login/config`, {
    method: "PUT",
    headers: { Authorization: `Bearer ${secret}`, "Content-Type": "application/json" },
    body: '{"login":"on"}',
  });
  assert.equal(enabled.status, 200);
  const login = (body = { role: "console" }, previous) =>
    mf.dispatchFetch(`${channel}/login`, {
      method: "POST",
      headers: {
        Authorization: `Bearer ${githubToken}`,
        "Content-Type": "application/json",
        ...(previous === undefined ? {} : { "X-Coor-Refresh": previous }),
      },
      body: JSON.stringify(body),
    });
  return {
    mf,
    secret,
    appSecret,
    githubToken,
    lines,
    call,
    login,
    permission: (value) => {
      permissions = value;
    },
  };
}

/** Sign in one console session and check its answer. */
export async function consoleLogin(login) {
  const answer = await login();
  assert.equal(answer.status, 201);
  assert.equal(answer.headers.get("Cache-Control"), "no-store");
  const session = await answer.json();
  assert.equal(session.role, "console");
  // No fixed 15-minute life (#154): the token row shows the 30-day idle limit.
  assert.equal(Date.parse(session.expires_at) - Date.parse(session.issued_at), 30 * 86_400_000);
  return session;
}
