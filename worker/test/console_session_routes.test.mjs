// Each route that a console session can reach runs the GitHub permission check first (NeoTech/agent-swarm#121); local Miniflare with a fake GitHub API only.

import assert from "node:assert/strict";
import { test } from "node:test";
import { ACTION_PATHS, actionOf } from "../dist/gate.js";
import { permits } from "../dist/token_rules.js";
import { setup } from "./support/console.mjs";

const WRITER = { pull: true, push: true, maintain: false, admin: false };

/** Each public route that admits a console session, with the internal path of the channel object that serves it. */
const ROUTES = [
  { path: "console?after=0", internal: "/console" },
  { path: "inbox", internal: "/inbox" },
  { path: "inbox", body: { through: 0 }, internal: "/inbox" },
  { path: "messages", body: { to: "all", kind: "msg", body: "hello", nonce: "console-route-walk" }, internal: "/send" },
  { path: "messages?after=0", internal: "/replay" },
  { path: "identity", internal: "/identity" },
  { path: "identity/revoke", body: {}, internal: "/identity/revoke" },
  { path: "presence", internal: "/presence" },
  // The channel notes (#338): each token reads them.
  { path: "notes", internal: "/notes" },
  { path: "metrics", internal: "/metrics" },
  { path: "audit", internal: "/audit" },
  { path: "leases", internal: "/lease/list" },
  // Issue #332: the Churning box. A clear of a key that does not churn changes nothing and answers 200.
  { path: "churn", internal: "/churn/list" },
  { path: "churn/clear", body: { key: "issue:1" }, internal: "/churn/clear" },
  // These two routes return before the action table of the channel object (the blocker of the second review).
  { path: "health", internal: "/health" },
  { path: "queue", body: { op: "list", kind: "merge" }, internal: "/workflow" },
];

test("the walk covers each route of the action table that a console session can use", () => {
  const permitted = ACTION_PATHS.filter((path) => permits("console", actionOf(path)));
  const walked = new Set(ROUTES.map((route) => route.internal));
  for (const path of permitted) assert.ok(walked.has(path), `no walk for ${path}: add it to ROUTES`);
});

test("after deny, each route that a console session can reach refuses it at the first request", async (t) => {
  const { secret, call, login, permission } = await setup(t);
  permission(WRITER);
  const allow = (value) => call("login/console", secret, { login: "ExampleUser", allow: value });
  for (const route of ROUTES) {
    const name = `${route.body === undefined ? "GET" : "POST"} ${route.path}`;
    assert.equal((await allow(true)).status, 200);
    const signedIn = await login();
    assert.equal(signedIn.status, 201, name);
    const { token } = await signedIn.json();
    // The session works on this route before deny: the refusal below comes from the check, not from the route.
    // A self-revoke would end the session, so that route is not called before deny.
    if (route.internal !== "/identity/revoke") {
      const before = await call(route.path, token, route.body);
      assert.ok(before.status < 400, `${name} admits a live session: ${before.status}`);
    }
    assert.equal((await allow(false)).status, 200);
    const after = await call(route.path, token, route.body);
    assert.equal(after.status, 401, `${name} refuses a denied login`);
    assert.match((await after.json()).error.message, /^session ended: .*console allow-list/, name);
  }
});
