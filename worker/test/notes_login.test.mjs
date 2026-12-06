// The agent id pattern of the channel notes at GitHub login (NeoTech/agent-swarm#338, docs/protocol.md section 27); local Miniflare test with a fake GitHub API.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { test } from "node:test";
import { Response } from "miniflare";
import { BASE, startBroker } from "./support/broker.mjs";
import { issueToken, newAdminSecret } from "./support/tokens.mjs";

const channel = BASE.replace("http:", "https:");
const client = "testclient";
const random = () => randomBytes(24).toString("hex");

test("GitHub login refuses a new agent id that does not match the pattern, and names the pattern", async (t) => {
  const secret = newAdminSecret();
  const appSecret = random();
  const githubToken = `gho_${random()}`;
  const mf = await startBroker({
    devAuth: false,
    bindings: { COOR_ADMIN_SECRET: secret, COOR_GITHUB_CLIENT_ID: client, COOR_GITHUB_CLIENT_SECRET: appSecret },
    outboundService: async (req) => {
      const url = new URL(req.url);
      if (url.pathname === `/applications/${client}/token`)
        return Response.json({ user: { login: "ExampleUser", id: 123 } });
      return Response.json({
        full_name: "NeoTech/Camcraft",
        private: false,
        permissions: { pull: true, push: true, maintain: true, admin: true },
      });
    },
  });
  t.after(() => mf.dispose());
  const admin = await issueToken(mf, secret, "admin-one", "channel-admin");
  const call = (path, method, body, bearer = admin.token, extra = {}) =>
    mf.dispatchFetch(`${channel}/${path}`, {
      method,
      headers: { Authorization: `Bearer ${bearer}`, "Content-Type": "application/json", ...extra },
      body: JSON.stringify(body),
    });
  assert.equal((await call("login/config", "PUT", { login: "on" })).status, 200);
  const login = (body, previous) =>
    call("login", "POST", body, githubToken, previous === undefined ? {} : { "X-Coor-Refresh": previous });

  // No notes: each name works as before.
  const old = await login({ agent: "worker-one" });
  assert.equal(old.status, 201);
  const oldToken = (await old.json()).token;
  assert.equal((await login({})).status, 201);

  const pattern = "<login>-<host>-<tool>";
  assert.equal((await call("notes", "PUT", { text: "Read AGENTS.md first.", agent_pattern: pattern })).status, 200);
  for (const body of [{ agent: "worker-two" }, {}, { agent: "mk-m5-claude.review" }]) {
    const refused = await login(body);
    assert.equal(refused.status, 400, JSON.stringify(body));
    const error = (await refused.json()).error;
    assert.equal(error.code, "agent_pattern");
    assert.ok(error.message.includes(pattern), error.message);
  }
  const good = await login({ agent: "mk-m5-claude" });
  assert.equal(good.status, 201);
  assert.equal((await good.json()).agent, "gh-123.mk-m5-claude");
  // A console session is not an agent: the pattern does not apply.
  const consoleLogin = await login({ role: "console" });
  assert.equal(consoleLogin.status, 201);
  // Each token reads the notes, also a console session; it cannot set them.
  const consoleToken = (await consoleLogin.json()).token;
  const read = await mf.dispatchFetch(`${channel}/notes`, { headers: { Authorization: `Bearer ${consoleToken}` } });
  assert.equal(read.status, 200);
  assert.equal((await read.json()).agent_pattern, pattern);
  assert.equal((await call("notes", "PUT", { text: "x", agent_pattern: null }, consoleToken)).status, 403);
  // A refresh keeps the id of the old credential, so a pattern set later does not lock out a running agent.
  const refreshed = await login({}, oldToken);
  assert.equal(refreshed.status, 201);
  assert.equal((await refreshed.json()).agent, "gh-123.worker-one");
  // An empty pattern changes no behaviour again.
  assert.equal((await call("notes", "PUT", { text: "Read AGENTS.md first.", agent_pattern: null })).status, 200);
  assert.equal((await login({ agent: "worker-three" })).status, 201);
});
