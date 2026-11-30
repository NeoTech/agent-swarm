// Local GitHub App and issue API mocks test the lease outbox, cleanup and drift in workerd and SQLite.

import assert from "node:assert/strict";
import { generateKeyPairSync, randomBytes, verify } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";
import { test } from "node:test";
import { GitHubMirror } from "../dist/github_mirror.js";
import { MessageLog } from "../dist/log.js";
import { AuditLog } from "../dist/audit.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { BASE, release, replay, startBroker, take } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";

const APP = 81;
const INSTALLATION = "82";
const REPO = "example/test";
const base = BASE.replace("NeoTech/Camcraft", REPO);

async function until(check) {
  const end = Date.now() + 8000;
  do {
    if (await check()) return;
    await delay(25);
  } while (Date.now() < end);
  assert.fail("timed out waiting for the GitHub mirror");
}

test("leases publish App-owned claims and clean them up on release or expiry", async (t) => {
  const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const token = randomBytes(32).toString("hex");
  const comments = new Map();
  const labels = new Set([19]);
  const issuePath = `/repos/${REPO}/issues`;
  let tokenRequests = 0;
  let tokenVerified = false;
  let nextComment = 1;
  async function outboundService(request) {
    const url = new URL(request.url);
    const { pathname, searchParams } = url;
    const { method } = request;
    const authorization = request.headers.get("authorization");
    if (url.origin !== "https://api.github.com") return new Response(null, { status: 403 });
    if (pathname === `/app/installations/${INSTALLATION}/access_tokens` && method === "POST") {
      tokenRequests++;
      const [header, payload, signature] = authorization.slice(7).split(".");
      const claims = JSON.parse(Buffer.from(payload, "base64url").toString());
      const body = await request.json();
      tokenVerified =
        claims.iss === String(APP) &&
        claims.exp - claims.iat === 600 &&
        body.repositories.join() === "test" &&
        body.permissions.issues === "write" &&
        verify("sha256", Buffer.from(`${header}.${payload}`), publicKey, Buffer.from(signature, "base64url"));
      return Response.json({ token, expires_at: new Date(Date.now() + 3600_000).toISOString() }, { status: 201 });
    }
    if (!pathname.startsWith(issuePath) || authorization !== `Bearer ${token}`)
      return new Response(null, { status: 403 });
    const path = pathname.slice(issuePath.length);
    const parts = path.split("/");
    const number = Number(parts[1]);
    if (method === "GET" && path === "") {
      const data = searchParams.get("labels") === "claimed" ? [...labels].map((number) => ({ number })) : [];
      return Response.json(data);
    }
    if (method === "GET" && parts[2] === "comments") {
      return Response.json([...comments.values()].filter((comment) => comment.issue === number));
    }
    if (method === "GET") {
      return Response.json({ state: "open", labels: labels.has(number) ? [{ name: "claimed" }] : [] });
    }
    if (method === "POST" && parts[2] === "comments") {
      const id = nextComment++;
      const comment = {
        id,
        issue: number,
        body: (await request.json()).body,
        performed_via_github_app: { id: APP },
      };
      comments.set(id, comment);
      return Response.json(comment, { status: 201 });
    }
    if (method === "POST" && parts[2] === "labels") {
      if ((await request.json()).labels.join() !== "claimed") return new Response(null, { status: 400 });
      labels.add(number);
      return Response.json([{ name: "claimed" }]);
    }
    if (method === "DELETE" && parts[1] === "comments") {
      return new Response(null, { status: comments.delete(Number(parts[2])) ? 204 : 404 });
    }
    if (method === "DELETE" && parts[2] === "labels")
      return new Response(null, { status: labels.delete(number) ? 204 : 404 });
    return new Response(null, { status: 500 });
  }
  const mf = await startBroker({
    outboundService,
    bindings: {
      COOR_GITHUB_REPO: REPO,
      COOR_GITHUB_APP_ID: String(APP),
      COOR_GITHUB_INSTALLATION_ID: INSTALLATION,
      COOR_GITHUB_PRIVATE_KEY: privateKey.export({ type: "pkcs8", format: "pem" }),
      COOR_TEST_LEASE_TTL_MS: "3500",
    },
  });
  t.after(() => mf.dispose());

  const first = await take(mf, "test-agent", { key: "issue:17", kind: "work" }, { base });
  assert.equal(first.status, 201);
  await until(() => labels.has(17));
  assert.match(comments.get(1).body, /^claimed: test-agent · .* · branch pending · plan: work on issue #17/);
  assert.ok(tokenVerified, "the mock verified the App JWT and token scope");
  assert.equal((await release(mf, "test-agent", "issue:17", { base })).status, 200);
  await until(() => !labels.has(17) && comments.size === 0);

  assert.equal((await take(mf, "test-agent", { key: "issue:18", kind: "research" }, { base })).status, 201);
  await until(() => labels.has(18));
  await until(() => !labels.has(18) && comments.size === 0);
  assert.ok((await replay(mf, "", { base })).body.messages.some(({ lease }) => lease?.op === "expire"));
  assert.equal(tokenRequests, 1);

  assert.equal((await take(mf, "test-agent", { key: "issue:19", kind: "work" }, { base })).status, 201);
  await delay(1200);
  assert.equal((await release(mf, "test-agent", "issue:19", { base })).status, 200);
  await delay(1200);
  assert.ok(labels.has(19));
  assert.equal(comments.size, 0);
});

test("a persisted outbox retries ambiguous writes, preserves claims during outages and reports drift", async () => {
  const db = storage();
  const log = new MessageLog(db);
  const now = Date.now();
  const comments = [];
  let posts = 0;
  let labels = false;
  let offline = false;
  const api = {
    appId: APP,
    async *items(path) {
      if (offline) throw new Error("offline");
      if (path.endsWith("/comments")) yield* comments;
      if (path.endsWith("labels=claimed") && labels) yield { number: 20 };
    },
    async issue(path, method, body) {
      if (offline) throw new Error("offline");
      if (method === undefined) return Response.json({ state: "open", labels: labels ? [{ name: "claimed" }] : [] });
      if (path.endsWith("/comments") && method === "POST") {
        posts++;
        comments.push({ id: 72, body: body.body, performed_via_github_app: { id: APP } });
        throw new Error("lost response");
      }
      if (path.endsWith("/labels") && method === "POST") labels = true;
      if (path.endsWith("/labels/claimed") && method === "DELETE") labels = false;
      if (path === "/comments/72" && method === "DELETE") comments.pop();
      return new Response(null, { status: 204 });
    },
  };
  let mirror = new GitHubMirror(db, api, REPO);
  const desk = new LeaseDesk(
    db,
    log,
    { ttlMs: 8_000_000, reviewLimitMs: 8_000_000 },
    new AuditLog(db),
    undefined,
    (event) => mirror.change(event),
  );
  const result = desk.take(REPO, "agent", { key: "issue:20", kind: "work", modules: [], pr: null }, now);
  assert.equal(result.status, 201);
  await mirror.run(log, now);
  assert.equal(posts, 1);
  assert.equal(labels, false);

  mirror = new GitHubMirror(db, api, REPO);
  await mirror.run(log, now + 30_000);
  assert.equal(posts, 1);
  assert.equal(labels, true);

  labels = false;
  const drift = await mirror.run(log, now + 3_630_000);
  assert.deepEqual(
    drift.map(({ event }) => event),
    ["github_claim_drift"],
  );
  assert.equal(labels, false);
  assert.deepEqual(await mirror.run(log, now + 7_230_000), []);

  labels = true;
  offline = true;
  assert.equal(desk.release(REPO, "agent", "issue:20", now + 7_230_001, null).status, 200);
  await mirror.run(log, now + 7_230_001);
  assert.equal(labels, true);
  assert.equal(comments.length, 1);
  offline = false;
  await mirror.run(log, now + 7_260_001);
  assert.equal(labels, false);
  assert.equal(comments.length, 0);
});

test("a failed claim delays only its issue and an ended unstarted lease makes no GitHub writes", async () => {
  const db = storage();
  const log = new MessageLog(db);
  const now = Date.now();
  const writes = [];
  const api = {
    appId: APP,
    async *items() {},
    async issue(path, method) {
      if (path === "/21") throw new Error("issue unavailable");
      if (method === undefined) return Response.json({ state: "open", labels: [] });
      writes.push([path, method]);
      return new Response(null, { status: 204 });
    },
  };
  const mirror = new GitHubMirror(db, api, REPO);
  const desk = new LeaseDesk(db, log, { ttlMs: 60_000, reviewLimitMs: 60_000 }, new AuditLog(db), undefined, (event) =>
    mirror.change(event),
  );
  for (const issue of [21, 22, 23]) {
    const input = { key: `issue:${issue}`, kind: "work", modules: [], pr: null };
    assert.equal(desk.take(REPO, "agent", input, now).status, 201);
  }
  assert.equal(desk.release(REPO, "agent", "issue:22", now, null).status, 200);
  await mirror.run(log, now);
  assert.deepEqual(writes, [
    ["/23/comments", "POST"],
    ["/23/labels", "POST"],
  ]);
});
