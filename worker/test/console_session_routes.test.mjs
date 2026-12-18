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
  // Issue #364: the host snapshots; each reader of presence reads them.
  { path: "host", internal: "/host/read" },
  // Issue #355: the model records and the tally, read with the presence rule.
  { path: "model", internal: "/model" },
  // The channel notes (#338): each token reads them.
  // The process version (#517) shares this login. The desk allows 20 GitHub logins a minute, and this walk already uses one per route.
  {
    path: "notes",
    internal: "/notes",
    extra: [
      { path: "process", internal: "/process" },
      {
        path: "process",
        method: "PUT",
        body: { version: 1, commit: "abcdef1", files: ["AGENTS.md"], summary: "A row." },
        internal: "/process/set",
        refuse: /^only an admin, a channel-admin or the coordinator/,
      },
    ],
  },
  { path: "metrics", internal: "/metrics" },
  { path: "audit", internal: "/audit" },
  { path: "leases", internal: "/lease/list" },
  // Issue #389: the build slot list is a lease list.
  { path: "build", internal: "/lease/build/list" },
  // Issue #332: the Churning box. A clear of a key that does not churn changes nothing and answers 200.
  { path: "churn", internal: "/churn/list" },
  { path: "churn/clear", body: { key: "issue:1" }, internal: "/churn/clear" },
  // Issue #304: the runner list, read with the presence rule. The service refuses each other operation to a console.
  { path: "runners", body: { op: "list" }, internal: "/runners" },
  // These two routes return before the action table of the channel object (the blocker of the second review).
  { path: "health", internal: "/health" },
  { path: "queue", body: { op: "list", kind: "merge" }, internal: "/workflow" },
];

test("the walk covers each route of the action table that a console session can use", () => {
  const permitted = ACTION_PATHS.filter((path) => permits("console", actionOf(path)));
  const walked = new Set(
    ROUTES.flatMap((route) => [route.internal, ...(route.extra ?? []).map((item) => item.internal)]),
  );
  for (const path of permitted) assert.ok(walked.has(path), `no walk for ${path}: add it to ROUTES`);
});

test("after deny, each route that a console session can reach refuses it at the first request", async (t) => {
  const { secret, call, login, permission } = await setup(t);
  permission(WRITER);
  const allow = (value) => call("login/console", secret, { login: "ExampleUser", allow: value });
  for (const route of ROUTES) {
    const name = `${route.method ?? (route.body === undefined ? "GET" : "POST")} ${route.path}`;
    assert.equal((await allow(true)).status, 200);
    const signedIn = await login();
    assert.equal(signedIn.status, 201, name);
    const { token, token_id } = await signedIn.json();
    // The session works on this route before deny: the refusal below comes from the check, not from the route.
    // A self-revoke would end the session, so that route is not called before deny.
    if (route.internal !== "/identity/revoke") {
      const before = await call(route.path, token, route.body, route.method);
      assert.ok(before.status < 400, `${name} admits a live session: ${before.status}`);
    }
    for (const extra of route.extra ?? []) {
      const extraName = `${extra.method ?? "GET"} ${extra.path}`;
      const answer = await call(extra.path, token, extra.body, extra.method);
      if (extra.refuse === undefined) {
        assert.ok(answer.status < 400, `${extraName} admits a live session: ${answer.status}`);
      } else {
        assert.equal(answer.status, 403, extraName);
        assert.match((await answer.json()).error.message, extra.refuse, extraName);
      }
    }
    assert.equal((await allow(false)).status, 200);
    const after = await call(route.path, token, route.body, route.method);
    // #303: the check suspends the session; the route serves nothing. The one exception is the revoke of the
    // session itself, which only lowers access.
    if (route.internal === "/identity/revoke") {
      assert.equal(after.status, 200, `${name} ends the suspended session`);
      assert.deepEqual((await after.json()).revoked, [token_id]);
      assert.equal((await call("identity", token)).status, 401, `${name}: the session is revoked`);
    } else {
      assert.equal(after.status, 403, `${name} refuses a denied login`);
      assert.match((await after.json()).error.message, /^session suspended: .*console allow-list/, name);
    }
    for (const extra of route.extra ?? []) {
      const extraName = `${extra.method ?? "GET"} ${extra.path} after deny`;
      const answer = await call(extra.path, token, extra.body, extra.method);
      assert.equal(answer.status, 403, extraName);
      assert.match((await answer.json()).error.message, /^session suspended: .*console allow-list/, extraName);
    }
    // A suspended session stays live and counts against the token limit of the agent: an explicit revoke ends it.
    const revoked = await call("tokens/revoke", secret, { token_id, reason: "route walk" });
    assert.equal(revoked.status, 200, name);
  }
});
