// The login header and the console/renew route of NeoTech/agent-swarm#381 (docs/protocol.md; GitHub OAuth refresh tokens); local Miniflare with a fake GitHub only.

import assert from "node:assert/strict";
import { test } from "node:test";
import { Response } from "miniflare";
import { BASE, startBroker } from "./support/broker.mjs";
import { newAdminSecret } from "./support/tokens.mjs";
import { waitForLog } from "./support/wait.mjs";

const channel = BASE.replace("http:", "https:");
const REFRESH = "ghr_TEST_first_refresh";

async function setup(t) {
  const secret = newAdminSecret();
  const lines = [];
  let serial = 0;
  const github = { access: "ghu_TEST_access_0", refresh: REFRESH, mode: "ok", renewals: [], push: true };
  const mf = await startBroker({
    devAuth: false,
    bindings: { COOR_ADMIN_SECRET: secret, COOR_GITHUB_CLIENT_ID: "testclient", COOR_GITHUB_CLIENT_SECRET: "app-x" },
    stdio: (out, err) => {
      for (const stream of [out, err]) stream.on("data", (chunk) => lines.push(String(chunk)));
    },
    outboundService: async (req) => {
      const url = new URL(req.url);
      if (url.origin === "https://github.com") {
        assert.equal(url.pathname, "/login/oauth/access_token");
        assert.equal(req.method, "POST");
        const form = new URLSearchParams(await req.text());
        assert.equal(form.get("grant_type"), "refresh_token");
        assert.equal(form.get("client_id"), "testclient");
        assert.equal(form.get("client_secret"), "app-x");
        github.renewals.push(form.get("refresh_token"));
        if (github.mode === "500") return new Response("down", { status: 500 });
        if (github.mode === "429") return new Response(null, { status: 429 });
        if (github.mode === "garbage") return new Response("<html>", { status: 200 });
        if (github.mode !== "ok") return Response.json({ error: github.mode }, { status: github.status ?? 200 });
        if (form.get("refresh_token") !== github.refresh) return Response.json({ error: "bad_refresh_token" });
        serial++;
        github.access = `ghu_TEST_access_${serial}`;
        github.refresh = `ghr_TEST_refresh_${serial}`;
        return Response.json({ access_token: github.access, refresh_token: github.refresh, expires_in: 28800 });
      }
      assert.equal(url.origin, "https://api.github.com");
      if (url.pathname === "/applications/testclient/token") {
        const body = await req.json();
        if (body.access_token !== github.access) return new Response(null, { status: 404 });
        const expires_at = new Date(Date.now() + 8 * 3_600_000).toISOString();
        return Response.json({ user: { login: "ExampleUser", id: 123 }, expires_at });
      }
      const permissions = { pull: true, push: github.push, admin: github.push, maintain: github.push };
      return Response.json({ full_name: "NeoTech/Camcraft", private: true, permissions });
    },
  });
  t.after(() => mf.dispose());
  const call = (path, token, { body, method, headers } = {}) =>
    mf.dispatchFetch(`${channel}/${path}`, {
      method: method ?? (body === undefined ? "GET" : "POST"),
      headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json", ...headers },
      ...(body === undefined ? {} : { body }),
    });
  assert.equal((await call("login/config", secret, { method: "PUT", body: '{"login":"on"}' })).status, 200);
  const login = (refresh, body = { role: "console" }) =>
    call("login", github.access, {
      body: JSON.stringify(body),
      headers: refresh === undefined ? {} : { "X-Coor-GitHub-Refresh": refresh },
    });
  const session = async (refresh = REFRESH) => {
    const answer = await login(refresh);
    assert.equal(answer.status, 201);
    return answer.json();
  };
  const renew = (token) => call("console/renew", token, { body: "{}" });
  const logs = () => lines.join("");
  return { mf, secret, github, call, login, session, renew, logs };
}

const code = async (answer) => (await answer.json()).error.code;

test("console/renew rotates the stored pair and keeps the coor token", async (t) => {
  const { github, call, session, renew, secret, logs } = await setup(t);
  const { token } = await session();
  const first = await renew(token);
  assert.equal(first.status, 200);
  assert.equal(first.headers.get("Cache-Control"), "no-store");
  const text = await first.text();
  assert.deepEqual(JSON.parse(text), { state: "renewed" });
  assert.equal((await renew(token)).status, 200, "a second request within 5 minutes makes no GitHub call");
  assert.deepEqual(github.renewals, [REFRESH]);
  assert.equal((await call("identity", token)).status, 200, "the same coor token works");
  const audit = await (await call("audit", token)).text();
  assert.match(audit, /console_renew/);
  assert.doesNotMatch(audit, /token_revoke|gh[our]_/);
  assert.doesNotMatch(await (await call("tokens", secret)).text(), /gh[our]_/);
  await waitForLog(logs, /"what":"console_renew"/, "the console_renew audit line");
  assert.doesNotMatch(logs(), /gh[our]_TEST/);
});

test("console/renew answers each failure with a code and no token text", async (t) => {
  const { github, call, session, renew, logs } = await setup(t);
  const { token } = await session();
  for (const mode of ["500", "429", "garbage", "slow_down"]) {
    github.mode = mode;
    const answer = await renew(token);
    assert.equal(answer.status, 502, mode);
    assert.equal(await code(answer), "github_unavailable");
  }
  github.mode = "incorrect_client_credentials";
  const config = await renew(token);
  assert.equal(config.status, 403);
  assert.equal(await code(config), "login_disabled");
  // The operator hold ends with the next good renewal.
  github.mode = "ok";
  assert.equal((await renew(token)).status, 200);
  const second = await session(github.refresh); // a new sign-in: the 5-minute throttle is per session
  github.mode = "bad_refresh_token";
  github.status = 400;
  for (let i = 0; i < 2; i++) {
    const refused = await renew(second.token);
    assert.equal(refused.status, 409);
    const body = await refused.text();
    assert.match(body, /sign_in_needed.*GitHub refused the stored renewal/);
    assert.doesNotMatch(body, /gh[our]_/);
  }
  assert.equal(github.renewals.length, 7, "a refused refresh token is not sent a second time");
  assert.equal((await call("identity", token)).status, 200, "nothing is revoked");
  assert.doesNotMatch(logs(), /gh[our]_TEST/);
});

test("one session can ask for 10 renewals in one minute", async (t) => {
  const { github, call, session, renew } = await setup(t);
  const { token } = await session();
  github.mode = "500";
  for (let i = 0; i < 10; i++) assert.equal((await renew(token)).status, 502);
  const limited = await renew(token);
  assert.equal(limited.status, 429);
  assert.ok(Number(limited.headers.get("Retry-After")) > 0);
  assert.equal(await code(limited), "rate_limited");
  assert.equal(github.renewals.length, 10);
  assert.equal((await call("identity", token)).status, 200, "the session stays");
});

test("an unknown refresh error after the access token ended is a refusal, not 24 hours of access", async (t) => {
  const { github, call, session, renew, logs } = await setup(t);
  const { token } = await session();
  github.access = "ghu_TEST_other_access"; // GitHub no longer accepts the stored access token
  github.mode = "invalid_grant";
  github.status = 400;
  const refused = await renew(token);
  assert.equal(refused.status, 409);
  assert.match(await refused.text(), /sign_in_needed/);
  assert.equal((await call("identity", token)).status, 403, "the session is suspended at once");
  assert.equal(github.renewals.length, 1);
  assert.doesNotMatch(logs(), /gh[our]_TEST/);
});

test("console/renew repeated in a loop makes one GitHub call and one audit entry", async (t) => {
  const { github, call, session, renew } = await setup(t);
  const { token } = await session();
  for (let i = 0; i < 5; i++) assert.equal((await renew(token)).status, 200);
  assert.equal(github.renewals.length, 1);
  assert.equal((await (await call("audit", token)).text()).match(/console_renew/g).length, 1);
});

test("console/renew refuses a session with no stored renewal, an ended session and a different role", async (t) => {
  const { github, secret, call, login, renew, session } = await setup(t);
  const legacy = await (await login()).json();
  const none = await renew(legacy.token);
  assert.equal(none.status, 409);
  assert.match(await none.text(), /no stored renewal/);
  assert.equal(github.renewals.length, 0);
  const agent = await (await login(REFRESH, { role: "worker", agent: "w" })).json();
  assert.equal((await renew(agent.token)).status, 403);
  assert.equal(github.renewals.length, 0, "an agent session is refused before any renewal");
  const ended = await session();
  await call("tokens/revoke", secret, {
    body: JSON.stringify({ token_id: ended.token_id, reason: "test" }),
  });
  const gone = await renew(ended.token);
  assert.equal(gone.status, 401);
  assert.match(await gone.text(), /session ended: revoked by/);
  assert.equal((await call("console/renew", legacy.token)).status, 405);
  assert.equal((await call("console/renew", legacy.token, { body: '{"x":1}' })).status, 400);
  assert.equal((await call("console/renew?x=1", legacy.token, { body: "{}" })).status, 400);
});

test("console/renew on a session that GitHub no longer permits reports the suspension", async (t) => {
  const { github, session, renew } = await setup(t);
  const { token } = await session();
  github.push = false;
  const lost = await renew(token);
  assert.equal(lost.status, 403);
  assert.equal(await code(lost), "session_suspended");
  github.push = true;
  assert.equal((await renew(token)).status, 200, "a suspended session renews and resumes");
});

test("a bad refresh header is refused with a fixed text and the body takes no new key", async (t) => {
  const { login } = await setup(t);
  for (const bad of ["ghu_TEST_wrong_prefix", "ghr_", `ghr_${"a".repeat(1021)}`, "ghr_TEST bad"]) {
    const answer = await login(bad);
    assert.equal(answer.status, 400, bad.slice(0, 20));
    const text = await answer.text();
    assert.doesNotMatch(text, /TEST|aaaa/);
  }
  assert.equal((await login(undefined, { role: "console", refresh_token: "x" })).status, 400);
  assert.equal((await login(`ghr_${"a".repeat(1020)}`)).status, 201);
});
