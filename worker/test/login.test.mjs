// Exercise GitHub login and broker authorization in Miniflare with a mock GitHub REST API.

import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { test } from "node:test";
import { Response } from "miniflare";

import { BASE, send, startBroker } from "./support/broker.mjs";
import { issueToken, listTokens, newAdminSecret } from "./support/tokens.mjs";
import { waitForLog } from "./support/wait.mjs";

const channel = BASE.replace("http:", "https:");
const client = "testclient";
const random = () => randomBytes(24).toString("hex");

for (const prefix of ["gho_", "ghu_"]) {
  test(`GitHub ${prefix} login checks the app, current access, role limits, and channel policy`, async (t) => {
    const secret = newAdminSecret();
    const appSecret = random();
    const githubToken = `${prefix}${random()}`;
    const lines = [];
    let calls = 0;
    let push = true;
    let access = true;
    let privateRepo = false;
    let repoStatus = 200;
    let repositoryName = "NEOTECH/CAMCRAFT";
    let permissions;
    let duringCheck;
    const collect = (stream) => stream.on("data", (chunk) => lines.push(String(chunk)));
    const mf = await startBroker({
      devAuth: false,
      bindings: {
        COOR_ADMIN_SECRET: secret,
        COOR_GITHUB_CLIENT_ID: client,
        COOR_GITHUB_CLIENT_SECRET: appSecret,
      },
      stdio: (out, err) => {
        collect(out);
        collect(err);
      },
      outboundService: async (req) => {
        calls++;
        const url = new URL(req.url);
        assert.equal(url.origin, "https://api.github.com");
        if (url.pathname === `/applications/${client}/token`) {
          assert.equal(req.method, "POST");
          assert.ok(req.headers.get("Authorization") === `Basic ${btoa(`${client}:${appSecret}`)}`);
          const body = await req.json();
          if (body.access_token !== githubToken) return new Response(null, { status: 404 });
          return Response.json({ user: { login: "ExampleUser", id: 123 } });
        }
        assert.equal(url.pathname, "/repos/neotech/camcraft");
        assert.equal(url.search, "");
        assert.equal(req.method, "GET");
        assert.ok(req.headers.get("Authorization") === `Bearer ${githubToken}`);
        if (duringCheck !== undefined) await duringCheck();
        return Response.json(
          {
            full_name: repositoryName,
            private: privateRepo,
            permissions: permissions ?? { pull: access, push: access && push },
          },
          { status: repoStatus },
        );
      },
    });
    t.after(() => mf.dispose());
    const config = (login, bearer) =>
      mf.dispatchFetch(`${channel}/login/config`, {
        method: "PUT",
        headers: { Authorization: `Bearer ${bearer}`, "Content-Type": "application/json" },
        body: JSON.stringify({ login }),
      });
    const exchange = (body, bearer = githubToken, base = channel, previous) =>
      mf.dispatchFetch(`${base}/login`, {
        method: "POST",
        headers: {
          Authorization: `Bearer ${bearer}`,
          "Content-Type": "application/json",
          ...(previous === undefined ? {} : { "X-Coor-Refresh": previous }),
        },
        body: JSON.stringify(body),
      });
    const worker = await issueToken(mf, secret, "worker-one", "worker");
    const admin = await issueToken(mf, secret, "admin-one", "channel-admin");
    assert.equal((await exchange({})).status, 403);
    assert.equal((await config("on", worker.token)).status, 403);
    assert.equal((await config("on", admin.token)).status, 200);
    const discovery = await mf.dispatchFetch(`${channel}/login`);
    assert.deepEqual(await discovery.json(), { client_id: client });
    assert.equal((await exchange({}, githubToken, BASE)).status, 400);
    assert.equal((await exchange({ role: "coordinator" })).status, 400);
    for (const prefix of ["ghr_", "ghs_", "ghp_", "github_pat_"]) {
      assert.equal((await exchange({}, `${prefix}${random()}`)).status, 401);
    }
    assert.equal(calls, 0);
    assert.equal((await exchange({}, `gho_${random()}`)).status, 401);

    const accepted = await exchange({ role: "worker", agent: "worker-one" });
    assert.equal(accepted.status, 201);
    assert.equal(accepted.headers.get("Cache-Control"), "no-store");
    const issued = await accepted.json();
    assert.equal(issued.role, "worker");
    assert.equal(issued.agent, "gh-123.worker-one");
    assert.equal(Date.parse(issued.expires_at) - Date.parse(issued.issued_at), 30 * 86_400_000);
    const message = await send(mf, { kind: "msg", to: "all", body: "hello" }, { token: issued.token });
    assert.equal(message.status, 201);
    assert.equal((await message.json()).from, "gh-123.worker-one");
    const list = await listTokens(mf, secret);
    assert.ok(!JSON.stringify(list.body).includes(issued.token));
    // The Worker writes its log line asynchronously: wait for it with a deadline (issue #223).
    const logged = await waitForLog(
      () => lines.join(""),
      /"who":"github:ExampleUser","what":"token_login"[^\n]*"why":"push"/,
      "the token_login audit line",
    );
    assert.ok(![githubToken, appSecret, secret, issued.token].some((value) => logged.includes(value)));

    push = false;
    // A public reader has pull=true even without collaborator access: the sign-in only records an access request (#336).
    assert.equal((await exchange({})).status, 202);
    assert.equal((await exchange({}, githubToken, channel, issued.token)).status, 409);
    privateRepo = true;
    const renewed = await exchange({}, githubToken, channel, issued.token);
    assert.equal(renewed.status, 201);
    const refreshed = await renewed.json();
    assert.equal(refreshed.role, "sender");
    assert.equal(refreshed.agent, issued.agent);
    assert.equal((await exchange({}, githubToken, channel, worker.token)).status, 403);
    const reader = await exchange({ role: "reader", agent: "reader-one" });
    assert.equal(reader.status, 201);
    const originalReader = await reader.json();
    assert.equal(originalReader.role, "reader");
    push = true;
    const reread = await exchange({}, githubToken, channel, originalReader.token);
    assert.equal(reread.status, 201);
    const newReader = await reread.json();
    assert.equal(newReader.role, "reader");
    assert.equal(newReader.agent, originalReader.agent);
    access = false;
    assert.equal((await exchange({})).status, 403);
    access = true;
    for (const status of [403, 404]) {
      repoStatus = status;
      assert.equal((await exchange({})).status, 403);
    }
    for (const status of [302, 429, 500]) {
      repoStatus = status;
      assert.equal((await exchange({})).status, 502);
    }
    repoStatus = 200;
    for (const invalid of [{}, { push: "true", pull: true }, { push: false, pull: "true" }]) {
      permissions = invalid;
      assert.equal((await exchange({})).status, 403);
    }
    permissions = undefined;
    for (const name of ["example/other", undefined]) {
      repositoryName = name;
      assert.equal((await exchange({})).status, 403);
    }
    repositoryName = "NEOTECH/CAMCRAFT";

    // Closing the route while GitHub is answering also prevents issuance.
    access = true;
    duringCheck = async () => assert.equal((await config("off", admin.token)).status, 200);
    assert.equal((await exchange({})).status, 403);
    assert.equal((await mf.dispatchFetch(`${channel}/login`)).status, 403);
  });
}

test("the channel limits GitHub checks and reports when the request can be retried", async (t) => {
  const secret = newAdminSecret();
  const token = `gho_${random()}`;
  const mf = await startBroker({
    devAuth: false,
    bindings: {
      COOR_ADMIN_SECRET: secret,
      COOR_GITHUB_CLIENT_ID: client,
      COOR_GITHUB_CLIENT_SECRET: random(),
    },
    outboundService: () => new Response(null, { status: 404 }),
  });
  t.after(() => mf.dispose());
  const enabled = await mf.dispatchFetch(`${channel}/login/config`, {
    method: "PUT",
    headers: { Authorization: `Bearer ${secret}`, "Content-Type": "application/json" },
    body: '{"login":"on"}',
  });
  assert.equal(enabled.status, 200);
  // Read each body in the same step as the status: an unread body can be
  // consumed by the harness before the test reads it.
  const attempts = await Promise.all(
    Array.from({ length: 40 }, async () => {
      const answer = await mf.dispatchFetch(`${channel}/login`, {
        method: "POST",
        headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
        body: "{}",
      });
      return {
        status: answer.status,
        retryAfter: answer.headers.get("Retry-After"),
        body: await answer.json(),
      };
    }),
  );
  const limited = attempts.find((answer) => answer.status === 429);
  assert.ok(limited);
  assert.ok(Number(limited.retryAfter) > 0);
  assert.equal(limited.body.error.code, "rate_limited");
});
