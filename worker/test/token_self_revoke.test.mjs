// Local tests of the identity revoke route of NeoTech/agent-swarm#254 in workerd through Miniflare: a token ends itself and no other token. NeoTech/agent-swarm#255 adds the console role token and the local test identity. Each secret and each token is made in the test run. No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { openStream, send, startBroker } from "./support/broker.mjs";
import { consoleLogin, setup } from "./support/console.mjs";
import { issueToken, listTokens, startTokenBroker } from "./support/tokens.mjs";

let mf;
let secret;
before(async () => {
  ({ mf, secret } = await startTokenBroker());
});
after(async () => {
  await mf?.dispose();
});

const channel = (name) => `http://localhost/v1/channels/NeoTech/${name}`;
// `body: null` sends no body and no Content-Type. `undefined` takes the default.
const own = async (bearer, base, { method = "POST", body = "{}", query = "", broker = mf } = {}) => {
  const res = await broker.dispatchFetch(`${base}/identity/revoke${query}`, {
    method,
    headers: {
      ...(bearer === undefined ? {} : { Authorization: `Bearer ${bearer}` }),
      ...(body === null ? {} : { "Content-Type": "application/json" }),
    },
    ...(body === null || method === "GET" ? {} : { body }),
  });
  return { status: res.status, body: await res.json() };
};

test("a token revokes itself and no other token of its agent", async () => {
  const base = channel("self-revoke");
  const admin = await issueToken(mf, secret, "self-admin", "admin", {}, { base });
  const mine = await issueToken(mf, secret, "self-worker", "worker", {}, { base });
  const kept = await issueToken(mf, secret, "self-worker", "worker", {}, { base });
  const stream = await openStream(mf, { token: mine.token, base, subscribe: 0 });

  assert.deepEqual(await own(mine.token, base), { status: 200, body: { revoked: [mine.token_id] } });
  await stream.until(() => stream.closeCode() !== null, "the stream of the revoked token closes");
  assert.equal(stream.closeCode(), 4401);
  assert.equal((await send(mf, { body: "after" }, { token: mine.token, base })).status, 401);
  // A revoked token is not live: a second call is refused, and never makes it live again.
  assert.equal((await own(mine.token, base)).status, 401);
  assert.equal((await send(mf, { body: "other" }, { token: kept.token, base })).status, 201);

  const states = (await listTokens(mf, secret, { base })).body.tokens.map((t) => [t.token_id, t.state, t.revoked_by]);
  assert.deepEqual(
    states.filter(([id]) => id !== admin.token_id).sort(),
    [
      [mine.token_id, "revoked", `self-worker (token ${mine.token_id})`],
      [kept.token_id, "live", undefined],
    ].sort(),
  );
  const audit = await mf.dispatchFetch(`${base}/audit?op=token_revoke`, {
    headers: { Authorization: `Bearer ${admin.token}` },
  });
  const text = await audit.text();
  assert.ok(!text.includes(mine.token) && !text.includes(secret));
  assert.deepEqual(
    JSON.parse(text).entries.map(({ who, why, token_ids }) => [who, why, token_ids]),
    [[`self-worker (token ${mine.token_id})`, "revoked by its holder", [mine.token_id]]],
  );
});

test("each token role can end itself; the admin secret and bad requests cannot", async () => {
  const base = channel("self-revoke-roles");
  for (const role of ["reader", "sender", "coordinator", "admin", "channel-admin", "bridge", "ci-reporter"]) {
    const token = await issueToken(mf, secret, `self-${role}`, role, {}, { base });
    assert.deepEqual(await own(token.token, base, { body: null }), {
      status: 200,
      body: { revoked: [token.token_id] },
    });
  }
  const token = await issueToken(mf, secret, "self-bad", "worker", {}, { base });
  // The admin secret is not an agent: on this route it is not a credential.
  assert.equal((await own(secret, base)).status, 401);
  assert.equal((await own(undefined, base)).status, 401);
  assert.equal((await own(token.token, base, { method: "GET", body: null })).status, 405);
  assert.equal((await own(token.token, base, { query: "?x=1" })).status, 400);
  // A field could name a different token: the route takes none.
  assert.equal((await own(token.token, base, { body: '{"token_id":"0123456789abcdef"}' })).status, 400);
  assert.equal((await own(token.token, base, { body: "{" })).status, 400);
  assert.equal((await send(mf, { body: "still live" }, { token: token.token, base })).status, 201);
});

test("a console role token revokes itself and no other console session", async (t) => {
  const { mf: broker, secret: admin, call, login } = await setup(t);
  // GitHub console login needs HTTPS.
  const base = channel("Camcraft").replace("http:", "https:");
  const mine = await consoleLogin(login);
  const kept = await consoleLogin(login);

  // A field could name a different session: the route takes none.
  const named = JSON.stringify({ token_id: kept.token_id });
  assert.equal((await own(mine.token, base, { broker, body: named })).status, 400);
  assert.equal((await call("console?after=0", mine.token)).status, 200);

  assert.deepEqual(await own(mine.token, base, { broker }), { status: 200, body: { revoked: [mine.token_id] } });
  const refused = await call("console?after=0", mine.token);
  assert.equal(refused.status, 401);
  assert.equal(
    (await refused.json()).error.message,
    `session ended: revoked by ${mine.agent} (token ${mine.token_id}): revoked by its holder`,
  );
  assert.equal((await own(mine.token, base, { broker })).status, 401);
  assert.equal((await call("console?after=0", kept.token)).status, 200);

  const rows = (await listTokens(broker, admin, { base })).body.tokens;
  assert.deepEqual(
    rows.map((row) => [row.token_id, row.state]).sort(),
    [
      [mine.token_id, "revoked"],
      [kept.token_id, "live"],
    ].sort(),
  );
});

test("the local test identity cannot revoke: it is not a token", async (t) => {
  // The dev identity needs a broker with no admin secret.
  const broker = await startBroker();
  t.after(() => broker.dispose());
  const base = channel("self-revoke-dev");
  for (const identity of ["dev:self-dev", "dev:self-dev:reader", "dev:self-dev:admin"]) {
    for (const body of ["{}", null]) {
      assert.deepEqual(await own(identity, base, { broker, body }), {
        status: 400,
        body: { error: { code: "bad_request", message: "only a token can revoke itself" } },
      });
    }
  }
  // The console role needs a GitHub login: the dev identity cannot take it.
  assert.equal((await own("dev:self-dev:console", base, { broker })).status, 403);
  const audit = await broker.dispatchFetch(`${base}/audit?op=token_revoke`, {
    headers: { Authorization: "Bearer dev:self-dev:admin" },
  });
  assert.equal(audit.status, 200);
  assert.deepEqual((await audit.json()).entries, []);
  assert.equal((await send(broker, { body: "still works" }, { agent: "self-dev", base })).status, 201);
  // A real token on the same broker does end itself: the 400 is for the identity, not for the route.
  const token = await issueToken(broker, "dev:self-dev:admin", "self-real", "worker", {}, { base });
  assert.deepEqual(await own(token.token, base, { broker }), { status: 200, body: { revoked: [token.token_id] } });
  assert.equal((await send(broker, { body: "after" }, { token: token.token, base })).status, 401);
});
