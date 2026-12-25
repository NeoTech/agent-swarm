// Broker route for lease metadata (issue #394): GitHub REST answers are local stubs; no network and no real token.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { test } from "node:test";
import {
  githubMeta,
  MAX_ENTRIES,
  MetaCache,
  META_ERROR_TTL_MS,
  META_MAX_WAIT_MS,
  META_TTL_MS,
  shapeIssue,
} from "../dist/github_meta.js";

const password = "p".repeat(32);
const env = {
  COOR_WEB_CONSOLE_AUTH: "operator:" + createHash("sha256").update(password).digest("hex"),
  COOR_GITHUB_TOKEN: "ghp_" + "t".repeat(36),
};
const auth = { Authorization: "Basic " + Buffer.from("operator:" + password).toString("base64") };
const ask = (cache, path = "/console/github/Example/Repo/issues/5", options = {}, bindings = env, clock) =>
  githubMeta(new Request("https://broker.test" + path, { headers: auth, ...options }), bindings, cache, clock, async () => true);

function harness(answer) {
  const state = { now: 1_000_000, calls: [] };
  const deps = {
    now: () => state.now,
    log: (line) => (state.logs ??= []).push(line),
    fetch: async (url, init) => {
      state.calls.push({ url, init });
      return answer(state);
    },
  };
  return { state, cache: new MetaCache(deps, "coor-test") };
}
const issue = (extra = {}) => ({
  title: "A title",
  state: "open",
  labels: [{ name: "P2", color: "ff0000", id: 9 }, { name: "bad", color: "red" }, 4],
  body: "Fixes #12 and refs #13. A secret body.",
  user: { login: "someone" },
  ...extra,
});
const ok = (body) => new Response(JSON.stringify(body), { status: 200 });

test("one lookup serves every tab and every later ask inside the cache time", async () => {
  const { state, cache } = harness(() => ok(issue()));
  const answers = await Promise.all([ask(cache), ask(cache), ask(cache)]);
  for (const answer of answers) assert.equal(answer.status, 200);
  assert.equal(state.calls.length, 1, "three concurrent tabs share one GitHub request");
  state.now += META_TTL_MS - 1;
  await ask(cache);
  assert.equal(state.calls.length, 1, "the cache holds for the whole time");
  state.now += 2;
  await ask(cache);
  assert.equal(state.calls.length, 2, "the cache expires");
  assert.equal(state.calls[0].url, "https://api.github.com/repos/example/repo/issues/5", "the target is lower case");
});

test("30 leases and 3 tabs for one hour use at most 30 reads in each cache period, not one for each tab", async () => {
  const { state, cache } = harness(() => ok(issue()));
  for (let minute = 0; minute < 60; minute++) {
    for (let tab = 0; tab < 3; tab++)
      for (let n = 1; n <= 30; n++) await ask(cache, `/console/github/example/repo/issues/${n}`);
    state.now += 60_000;
  }
  assert.equal(state.calls.length, 30 * 12, "30 targets, one read each 5 minutes");
});

test("the answer has title, state, labels and PR refs only: no body, no user, no label id", async () => {
  const { cache } = harness(() => ok(issue({ pull_request: { url: "x" } })));
  const body = await (await ask(cache)).json();
  assert.deepEqual(body, {
    title: "A title",
    state: "open",
    pr: true,
    refs: [12, 13],
    labels: [
      { name: "P2", color: "ff0000" },
      { name: "bad", color: null },
    ],
  });
  assert.equal(JSON.stringify(body).includes("secret"), false);
  assert.equal(shapeIssue({ title: 4 }), null);
  assert.deepEqual(shapeIssue(issue()).refs, [], "an issue has no refs");
});

test("the token goes only to api.github.com in a header and never to the browser or the log", async () => {
  const { state, cache } = harness(() => ok(issue()));
  const answer = await ask(cache);
  assert.equal(state.calls[0].init.headers.Authorization, "Bearer " + env.COOR_GITHUB_TOKEN);
  assert.equal(state.calls[0].init.redirect, "manual");
  const text = JSON.stringify([...answer.headers]) + (await answer.text()) + JSON.stringify(state.logs ?? []);
  assert.equal(text.includes(env.COOR_GITHUB_TOKEN), false);
  const none = harness(() => ok(issue()));
  await ask(none.cache, "/console/github/example/repo/issues/6", {}, { ...env, COOR_GITHUB_TOKEN: undefined });
  assert.equal("Authorization" in none.state.calls[0].init.headers, false, "no token: no login header");
});

test("a rate limit answers 429 with the retry time, keeps good data, and pauses all targets", async () => {
  let limit = false;
  const { state, cache } = harness((s) =>
    limit
      ? new Response("{}", {
          status: 403,
          headers: { "x-ratelimit-reset": String(Math.ceil((s.now + 600_000) / 1000)) },
        })
      : ok(issue()),
  );
  await ask(cache, "/console/github/example/repo/issues/1");
  state.now += META_TTL_MS + 1;
  limit = true;
  const stale = await ask(cache, "/console/github/example/repo/issues/1");
  assert.equal(stale.status, 200, "the last good data stays");
  const other = await ask(cache, "/console/github/example/repo/issues/2");
  assert.equal(other.status, 429);
  const body = await other.json();
  assert.equal(body.error, "rate_limited");
  assert.ok(body.retry_at >= state.now + 590_000, "the reset time of GitHub");
  assert.ok(Number(other.headers.get("retry-after")) > 0);
  const before = state.calls.length;
  await ask(cache, "/console/github/example/repo/issues/3");
  assert.equal(state.calls.length, before, "no GitHub call while paused");
  state.now = body.retry_at + 1;
  limit = false;
  assert.equal((await ask(cache, "/console/github/example/repo/issues/2")).status, 200, "reads again after the reset");
});

test("a rate limit without a reset time pauses at least one minute", async () => {
  const { state, cache } = harness(() => new Response("{}", { status: 429 }));
  const body = await (await ask(cache)).json();
  assert.equal(body.retry_at, state.now + 60_000);
});

test("404 and failures are kept for one minute and not repeated; a thrown fetch is a clean 502", async () => {
  const codes = [404, 500];
  const { state, cache } = harness(() => new Response("{}", { status: codes.shift() }));
  assert.equal((await ask(cache, "/console/github/example/repo/issues/1")).status, 404);
  assert.equal((await ask(cache, "/console/github/example/repo/issues/1")).status, 404);
  assert.equal((await ask(cache, "/console/github/example/repo/issues/2")).status, 502);
  assert.equal(state.calls.length, 2);
  state.now += META_ERROR_TTL_MS + 1;
  const broken = harness(() => {
    throw new Error("network down");
  });
  const answer = await ask(broken.cache);
  assert.equal(answer.status, 502);
  assert.deepEqual(await answer.json(), { error: "bad_gateway" });
});

test("the route needs the console login, GET, no query and a valid target", async () => {
  const { state, cache } = harness(() => ok(issue()));
  const bare = await githubMeta(new Request("https://broker.test/console/github/example/repo/issues/5"), env, cache);
  assert.equal(bare.status, 401);
  assert.equal((await ask(cache, undefined, { method: "POST" })).status, 405);
  assert.equal((await ask(cache, "/console/github/example/repo/issues/5?x=1")).status, 400);
  for (const path of [
    "/console/github/example/repo/issues/0",
    "/console/github/example/repo/pulls/5",
    "/console/github/example/../issues/5",
    "/console/github/example/%2e%2e/issues/5",
    "/console/github/-bad/repo/issues/5",
    "/console/github/example/repo/issues/5/extra",
    "/console/github/example/repo/issues/12345678901",
  ])
    assert.equal((await ask(cache, path)).status, 400, path);
  assert.equal(state.calls.length, 0, "a refused ask never reaches GitHub");
});

test("three concurrent reads share one GitHub request while it is still open", async () => {
  let release;
  const gate = new Promise((resolve) => (release = resolve));
  const { state, cache } = harness(async () => {
    await gate;
    return ok(issue());
  });
  const reads = [
    cache.read("a/b/issues/1", undefined),
    cache.read("a/b/issues/1", undefined),
    cache.read("a/b/issues/1", undefined),
  ];
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(state.calls.length, 1, "one request is open for three readers");
  release();
  for (const entry of await Promise.all(reads)) assert.equal(entry.status, 200);
  assert.equal(state.calls.length, 1);
});

test("a shared lookup that never settles does not block the target for ever", async () => {
  let first = true;
  const { state, cache } = harness(() => {
    if (!first) return ok(issue());
    first = false;
    return new Promise(() => {});
  });
  void cache.read("a/b/issues/1", undefined);
  await new Promise((resolve) => setImmediate(resolve));
  state.now += META_MAX_WAIT_MS - 1;
  void cache.read("a/b/issues/1", undefined);
  assert.equal(state.calls.length, 1, "inside the wait limit the lookup is shared");
  state.now += 2;
  const entry = await cache.read("a/b/issues/1", undefined);
  assert.equal(entry.status, 200, "after the wait limit a new lookup runs");
  assert.equal(state.calls.length, 2);
});

test("a wrong token (401) and a GitHub outage (5xx) are logged with the status code and no secret", async () => {
  const codes = [401, 503];
  const { state, cache } = harness(() => new Response("{}", { status: codes.shift() }));
  await ask(cache, "/console/github/example/repo/issues/1");
  await ask(cache, "/console/github/example/repo/issues/2");
  const logs = (state.logs ?? []).join("\n");
  assert.match(logs, /answered 401/);
  assert.match(logs, /answered 503/);
  assert.equal(logs.includes(env.COOR_GITHUB_TOKEN), false);
});

test("a 5xx answer and a thrown fetch keep the last good data for one more minute", async () => {
  for (const failure of [() => new Response("{}", { status: 502 }), () => Promise.reject(new Error("down"))]) {
    let fail = false;
    const { state, cache } = harness(() => (fail ? failure() : ok(issue())));
    await ask(cache);
    state.now += META_TTL_MS + 1;
    fail = true;
    const kept = await (await ask(cache)).json();
    assert.equal(kept.title, "A title", "the good data stays");
    const calls = state.calls.length;
    await ask(cache);
    assert.equal(state.calls.length, calls, "the failure is not repeated inside the minute");
  }
});

test("the cache holds at most MAX_ENTRIES targets and drops the oldest", async () => {
  const { state, cache } = harness(() => ok(issue()));
  for (let n = 1; n <= MAX_ENTRIES + 1; n++) await cache.read(`a/b/issues/${n}`, undefined);
  assert.equal(state.calls.length, MAX_ENTRIES + 1);
  await cache.read(`a/b/issues/${MAX_ENTRIES + 1}`, undefined);
  assert.equal(state.calls.length, MAX_ENTRIES + 1, "the newest is cached");
  await cache.read("a/b/issues/1", undefined);
  assert.equal(state.calls.length, MAX_ENTRIES + 2, "the oldest was dropped");
});

test("Retry-After as an HTTP date pauses until that date", async () => {
  const { state, cache } = harness(
    (s) => new Response("{}", { status: 429, headers: { "retry-after": new Date(s.now + 300_000).toUTCString() } }),
  );
  const body = await (await ask(cache)).json();
  assert.ok(Math.abs(body.retry_at - (state.now + 300_000)) < 1000, "the date, to the second");
});

test("a repository that is not a known channel is refused before the cache", async () => {
  const { state, cache } = harness(() => ok(issue()));
  const request = new Request("https://broker.test/console/github/example/other/issues/5", { headers: auth });
  const answer = await githubMeta(request, env, cache, undefined, async (key) => key === "example/repo");
  assert.equal(answer.status, 404);
  assert.equal(state.calls.length, 0);
});
