// Queue integration tests in local workerd with a generated GitHub App key and mocked GitHub REST responses; issue #82.

import assert from "node:assert/strict";
import { generateKeyPairSync, randomBytes } from "node:crypto";
import { test } from "node:test";
import { GitHubApi } from "../dist/github_api.js";
import { BASE, auth, listLeases, release, replay, startBroker, take } from "./support/broker.mjs";

const REPO = "example/queue";
const BASE_URL = BASE.replace("NeoTech/Camcraft", REPO);
const HEAD = "a".repeat(40);
const MOVED = "b".repeat(40);

async function fixture(t) {
  const { privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const installationToken = randomBytes(32).toString("hex");
  const pulls = new Map();
  const reviews = new Map();
  const reviewPages = new Map();
  const issuePages = [];
  const holds = [];
  let issueFacts;
  const requests = [];
  let offline = false;
  let scopeOK = false;
  const mf = await startBroker({
    bindings: {
      COOR_GITHUB_REPO: REPO,
      COOR_GITHUB_APP_ID: "82",
      COOR_GITHUB_INSTALLATION_ID: "83",
      COOR_GITHUB_PRIVATE_KEY: privateKey.export({ type: "pkcs8", format: "pem" }),
    },
    async outboundService(request) {
      const url = new URL(request.url);
      requests.push({ method: request.method, path: url.pathname, query: url.search });
      if (offline) return new Response(null, { status: 503 });
      if (url.origin !== "https://api.github.com") return new Response(null, { status: 403 });
      if (url.pathname === "/app/installations/83/access_tokens" && request.method === "POST") {
        const input = await request.json();
        scopeOK = input.permissions.pull_requests === "read" && input.repositories.join() === "queue";
        return Response.json(
          { token: installationToken, expires_at: new Date(Date.now() + 3600_000).toISOString() },
          { status: 201 },
        );
      }
      if (request.headers.get("Authorization") !== `Bearer ${installationToken}`)
        return new Response(null, { status: 403 });
      const paged = (pages) => {
        const page = Number(url.searchParams.get("page") ?? 1);
        return Response.json(
          pages[page - 1] ?? [],
          page < pages.length ? { headers: { Link: '<https://api.github.com/next>; rel="next"' } } : {},
        );
      };
      if (url.pathname === `/repos/${REPO}/issues`) {
        if (!url.searchParams.has("labels") && issuePages.length) return paged(issuePages);
        return Response.json(
          url.searchParams.has("labels")
            ? []
            : (issueFacts ?? holds.map((number) => ({ number, title: "main is red", state: "open" }))),
        );
      }
      const match = new RegExp(`^/repos/${REPO}/pulls/([0-9]+)(/reviews)?$`).exec(url.pathname);
      if (match && request.method === "GET") {
        const pr = Number(match[1]);
        if (match[2]) return reviewPages.has(pr) ? paged(reviewPages.get(pr)) : Response.json(reviews.get(pr) ?? []);
        return pulls.has(pr) ? Response.json(pulls.get(pr)) : new Response(null, { status: 404 });
      }
      return new Response(null, { status: 404 });
    },
  });
  t.after(() => mf.dispose());
  async function call(body, agent = "agent-a", role = "worker", base = BASE_URL) {
    const response = await mf.dispatchFetch(`${base}/queue`, {
      method: "POST",
      headers: { ...auth(`${agent}:${role}`), "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    return { status: response.status, body: await response.json() };
  }
  function pull(pr, changes = {}) {
    pulls.set(pr, { number: pr, state: "open", head: { sha: HEAD }, base: { ref: "main" }, body: "", ...changes });
  }
  const enqueue = (pr, agent = "agent-a", kind = "review") =>
    call({ op: "enqueue", kind, pr, head: HEAD, base: "main", ...(kind === "review" ? { host: agent } : {}) }, agent);
  const next = (pr, agent = "agent-a", kind = "review") =>
    call({ op: "next", kind, pr, head: HEAD, base: "main" }, agent);
  const identity = (entry, op = "check") => ({
    op,
    kind: entry.kind,
    pr: entry.pr,
    head: entry.head,
    base: entry.base,
    lease_id: entry.lease_id,
  });
  return {
    mf,
    pulls,
    reviews,
    reviewPages,
    issuePages,
    holds,
    requests,
    call,
    pull,
    enqueue,
    next,
    identity,
    offline: (value) => (offline = value),
    scopeOK: () => scopeOK,
    issueFacts: (value) => (issueFacts = value),
  };
}
function good(answer) {
  assert.ok(answer.status >= 200 && answer.status < 300, JSON.stringify(answer.body));
  return answer.body;
}

test("HTTP review queue runs two reviews, fences ownership and excludes the legacy lock", async (t) => {
  const f = await fixture(t);
  f.pull(1);
  f.pull(2);
  f.pull(3);
  const queued = good(await f.enqueue(1));
  assert.equal(queued.state, "reserved");
  const first = good(await f.next(1));
  good(await f.enqueue(2, "agent-b"));
  const second = good(await f.next(2, "agent-b"));
  good(await f.enqueue(3, "agent-c"));
  assert.equal((await f.next(3, "agent-c")).status, 409);
  good(await f.call(f.identity(first)));
  assert.equal((await f.call(f.identity(first), "agent-b")).status, 409);
  assert.equal(
    (await take(f.mf, "legacy-agent", { key: "review", kind: "review", pr: 9 }, { base: BASE_URL })).status,
    409,
  );
  good(await f.call(f.identity(first, "release")));
  good(await f.call(f.identity(second), "agent-b"));
  const third = good(await f.next(3, "agent-c"));
  assert.equal(third.pr, 3);
  const listed = await listLeases(f.mf, "agent-a", { base: BASE_URL });
  assert.equal(listed.status, 200);
  assert.ok(listed.body.queue.entries.some((entry) => entry.pr === 3 && entry.state === "active"));
  const log = await replay(f.mf, "", { base: BASE_URL });
  assert.ok(
    log.body.messages.some(
      (event) => event.kind === "event" && event.event === "review_ready" && event.to === "agent-c",
    ),
  );
  const ready = log.body.messages.find((event) => event.event === "review_ready" && event.to === "agent-c");
  const metadata = JSON.parse(ready.body);
  assert.equal(metadata.kind, "review");
  assert.equal(metadata.key, "review:3");
  assert.equal(metadata.pr, 3);
  assert.equal(metadata.head, HEAD);
  assert.equal(metadata.base, "main");
  assert.equal(typeof metadata.reserved_until, "number");
  assert.ok(metadata.reserved_until > Date.parse(ready.ts));
  assert.equal(metadata.lease_id, third.lease_id);
  assert.ok(f.scopeOK(), "the App token request includes pull request read access");
  assert.ok(
    f.requests
      .filter((request) => request.method !== "GET")
      .every((request) => request.path === "/app/installations/83/access_tokens"),
    "the queue does not write to GitHub",
  );
});

test("a live legacy review prevents reservation until the legacy lease ends", async (t) => {
  const f = await fixture(t);
  f.pull(1);
  assert.equal(
    (await take(f.mf, "legacy-agent", { key: "review", kind: "review", pr: 9 }, { base: BASE_URL })).status,
    201,
  );
  const queued = good(await f.enqueue(1));
  assert.equal(queued.state, "waiting");
  assert.equal((await f.next(1)).status, 409);
  assert.equal((await release(f.mf, "legacy-agent", "review", { base: BASE_URL })).status, 200);
  good(await f.call({ op: "list", kind: "review" }));
  assert.equal(good(await f.next(1)).state, "active");
});

test("HTTP merge queue enforces holds, admin priority and one merge for each base", async (t) => {
  const f = await fixture(t);
  f.holds.push(40);
  f.pull(1);
  f.pull(2, { body: "Fixes #40" });
  f.pull(3);
  good(await f.enqueue(1, "agent-a", "merge"));
  assert.equal((await f.next(1, "agent-a", "merge")).status, 409);
  good(await f.enqueue(2, "agent-b", "merge"));
  const fix = good(await f.call({ op: "next", kind: "merge", base: "main" }, "agent-c"));
  assert.equal(fix.pr, 2);
  assert.equal((await f.call({ op: "next", kind: "merge", base: "main" }, "agent-d")).status, 409);
  good(await f.call(f.identity(fix, "release"), "agent-c"));
  const hold = { op: "hold", kind: "merge", hold: true, reason: "release freeze" };
  assert.equal((await f.call(hold)).status, 403);
  good(await f.call(hold, "coordinator", "coordinator"));
  good(await f.enqueue(3, "agent-c", "merge"));
  const priority = {
    op: "priority",
    kind: "merge",
    pr: 3,
    head: HEAD,
    base: "main",
    priority: "fix-hold",
    reason: "repair release",
  };
  assert.equal((await f.call(priority)).status, 403);
  // A channel-admin manages tokens only. It cannot lift a hold or change queue limits.
  assert.equal((await f.call(priority, "team-admin", "channel-admin")).status, 403);
  const rules = { op: "rules", kind: "review", review_limit: 32, reason: "capacity" };
  assert.equal((await f.call(rules, "team-admin", "channel-admin")).status, 403);
  assert.equal((await f.call({ op: "next", kind: "merge", base: "main" })).status, 409);
  good(await f.call(priority, "admin", "admin"));
  const chosen = good(await f.call({ op: "next", kind: "merge", base: "main" }, "merger"));
  assert.equal(chosen.pr, 3);
  assert.equal((await f.call(f.identity(chosen), "agent-c")).status, 409);
  good(await f.call(f.identity(chosen), "merger"));
});

test("fresh GitHub head and review changes void merge entries; outages refuse grants and checks", async (t) => {
  const f = await fixture(t);
  f.pull(1);
  good(await f.enqueue(1, "agent-a", "merge"));
  const active = good(await f.next(1, "agent-a", "merge"));
  f.offline(true);
  assert.equal((await f.call(f.identity(active))).status, 503);
  assert.equal((await f.call({ op: "next", kind: "merge", base: "main" }, "agent-b")).status, 503);
  // Release remains available during an outage.
  good(await f.call(f.identity(active, "release")));
  f.offline(false);
  f.pull(2);
  good(await f.enqueue(2, "agent-a", "merge"));
  f.pull(2, { head: { sha: MOVED } });
  assert.equal((await f.next(2, "agent-a", "merge")).status, 409);
  f.pull(3);
  good(await f.enqueue(3, "agent-a", "merge"));
  f.reviews.set(3, [{ user: { id: 7 }, state: "CHANGES_REQUESTED" }]);
  assert.equal((await f.next(3, "agent-a", "merge")).status, 409);
  const listed = good(await f.call({ op: "list", kind: "merge" }));
  assert.equal(listed.mode, "github");
  assert.ok(!listed.entries.some((entry) => entry.pr === 2 || entry.pr === 3));
});

test("queue edge validates roles and refuses a different repository channel", async (t) => {
  const f = await fixture(t);
  f.pull(1);
  assert.equal((await f.enqueue(1)).status, 201);
  const body = { op: "enqueue", kind: "review", pr: 1, head: HEAD, base: "main", host: "host" };
  assert.equal((await f.call(body, "reader", "reader")).status, 403);
  assert.equal((await f.call({ ...body, priority: "fix-hold" })).status, 400);
  const other = await f.call(body, "agent-a", "worker", BASE_URL.replace(REPO, "example/other"));
  assert.ok(other.status >= 400, "facts from one repository must not grant leases in a different channel");
});

test("malformed GitHub hold and review facts refuse queue grants", async (t) => {
  const f = await fixture(t);
  f.pull(1);
  const valid = { number: 40, title: "main is red", state: "open" };
  for (const issue of [
    { ...valid, number: "40" },
    { ...valid, number: 0 },
    { ...valid, title: null },
    { ...valid, state: "unexpected" },
    { number: 40, title: "main is red" },
  ]) {
    f.issueFacts([issue]);
    assert.equal((await f.enqueue(1)).status, 503);
  }
  f.issueFacts([]);
  for (const review of [
    { user: { id: 7 }, state: "unexpected" },
    { user: { id: 0 }, state: "APPROVED" },
    { user: { id: "7" }, state: "APPROVED" },
    { state: "CHANGES_REQUESTED" },
  ]) {
    f.reviews.set(1, [review]);
    assert.equal((await f.enqueue(1)).status, 503);
  }
  f.reviews.set(1, []);
  assert.equal(good(await f.call({ op: "list", kind: "review" })).entries.length, 0);
});

test("merge next cannot skip the first entry or accept a wrong supplied head", async (t) => {
  const f = await fixture(t);
  f.pull(1);
  f.pull(2);
  good(await f.enqueue(1, "agent-a", "merge"));
  good(await f.enqueue(2, "agent-b", "merge"));
  assert.equal((await f.next(2, "merger", "merge")).status, 409);
  assert.equal((await f.call({ op: "next", kind: "merge", pr: 1, head: MOVED, base: "main" }, "merger")).status, 409);
  const first = good(await f.next(1, "merger", "merge"));
  assert.equal(first.pr, 1);
  assert.equal((await f.call({ op: "next", kind: "merge", pr: 1, head: MOVED, base: "main" }, "merger")).status, 409);
});

test("GitHub pagination includes later hold issues and later change requests", async (t) => {
  const f = await fixture(t);
  f.issuePages.push([], [{ number: 40, title: "main is red", state: "open" }]);
  f.pull(1);
  good(await f.enqueue(1, "agent-a", "merge"));
  assert.equal((await f.next(1, "agent-a", "merge")).status, 409);
  f.pull(1, { body: "Fixes #40" });
  const fix = good(await f.next(1, "agent-a", "merge"));
  good(await f.call(f.identity(fix, "release")));
  f.pull(2, { body: "Fixes #40" });
  f.reviewPages.set(2, [[{ user: { id: 7 }, state: "APPROVED" }], [{ user: { id: 8 }, state: "CHANGES_REQUESTED" }]]);
  assert.equal((await f.enqueue(2, "agent-b", "merge")).status, 409);
  assert.ok(f.requests.some((request) => request.path.endsWith("/issues") && request.query.includes("page=2")));
  assert.ok(f.requests.some((request) => request.path.endsWith("/2/reviews") && request.query.includes("page=2")));
});

test("an expired GitHub read budget stops before key parsing or network access", async () => {
  const api = new GitHubApi("example/repo", { app: 1, installation: "1", privateKey: "" }, true);
  await assert.rejects(api.pull("/1", 0), /budget/);
  await assert.rejects(async () => {
    for await (const item of api.pullItems("/1/reviews", 0)) assert.fail(`unexpected item ${typeof item}`);
  }, /budget/);
  await assert.rejects(async () => {
    for await (const item of api.items("?state=open", false, 0)) assert.fail(`unexpected item ${typeof item}`);
  }, /budget/);
});

test("a full queue stays below the request budget and can free capacity", async (t) => {
  const f = await fixture(t);
  for (let pr = 1; pr <= 11; pr++) f.pull(pr);
  for (let pr = 1; pr <= 10; pr++) good(await f.enqueue(pr));
  const start = f.requests.length;
  const full = await f.enqueue(11);
  assert.equal(full.status, 413);
  assert.equal(full.body.error.code, "queue_full");
  assert.ok(f.requests.length - start <= 24, "one issue page, eleven PRs and eleven review pages fit");
  const listed = good(await f.call({ op: "list", kind: "review" }));
  assert.equal(listed.entries.length, 10);
  good(await f.call({ op: "cancel", kind: "review", pr: 10, head: HEAD, base: "main" }));
  good(await f.enqueue(11));
  const lease = good(await f.next(1));
  good(await f.call(f.identity(lease)));
});
