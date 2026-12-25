// Client version reporting from issue #132 and the release target of issue #159; local Miniflare and WHATWG DOM mocks only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, auth, startBroker } from "./support/broker.mjs";
import { browser } from "./helpers/web_console_browser.mjs";
import { waitFor } from "./support/wait.mjs";
import {
  DEFAULT_RELEASE_REPO,
  RELEASE_RETRY_MS,
  RELEASE_TTL_MS,
  ReleaseCache,
  readLimited,
  releaseRepo,
  releaseTarget,
  releaseVersion,
} from "../dist/latest_release.js";
import { BUILD_VERSION } from "../dist/version.js";

test("authenticated HTTP and stream requests update the reported version", async (t) => {
  const password = randomBytes(32).toString("base64url");
  const mf = await startBroker({
    bindings: { COOR_WEB_CONSOLE_VIEW: "viewer:" + createHash("sha256").update(password).digest("hex") },
  });
  t.after(() => mf.dispose());
  const headers = { ...auth("version-worker"), "User-Agent": "coor/0.1.0" };
  assert.equal((await mf.dispatchFetch(`${BASE}/identity`, { headers })).status, 200);
  const fleet = async () => {
    const response = await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console`, {
      headers: { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` },
    });
    assert.equal(response.status, 200);
    return response.json();
  };
  assert.equal((await fleet()).agents.find((a) => a.agent_id === "version-worker").client_version, "0.1.0");
  const response = await mf.dispatchFetch(`${BASE}/stream`, { headers: { ...headers, Upgrade: "websocket" } });
  assert.equal(response.status, 101);
  response.webSocket.accept();
  headers["User-Agent"] = "coor/0.1.2-dev.3+abcdef0";
  await mf.dispatchFetch(`${BASE}/health`, { headers });
  const presence = await (await mf.dispatchFetch(`${BASE}/presence`, { headers: auth("observer") })).json();
  assert.equal(presence.streams[0].client_version, "0.1.2-dev.3+abcdef0");
  assert.equal(
    (await fleet()).agents.find((a) => a.agent_id === "version-worker").client_version,
    "0.1.2-dev.3+abcdef0",
  );
  delete headers["User-Agent"];
  await mf.dispatchFetch(`${BASE}/identity`, { headers });
  assert.equal((await fleet()).agents.find((a) => a.agent_id === "version-worker").client_version, null);
  response.webSocket.close();
});

test("viewer fleet displays versions and filters outdated clients", async () => {
  const versions = ["0.1.1", "0.1.2", "0.0.9", "0.1.3-dev.1+abcdef0", null, "0.1.10"];
  const ui = await browser({
    channels: ["example/repo"],
    snapshot: async () => ({
      ok: true,
      json: async () => ({
        agents: versions.map((client_version, i) => ({ agent_id: `agent-${i}`, role: "worker", client_version })),
        leases: [],
        messages: [],
        last_seq: 0,
        broker: { version: "0.1.2", latest_release: "0.1.2" },
      }),
    }),
  });
  const rows = ui.el("fleet").children;
  assert.equal(rows[0].children.at(-1).getAttribute("data-label"), "Version");
  assert.match(rows[0].children.at(-1).textContent, /update: v0.1.1 → v0.1.2/);
  assert.equal(rows[0].children.at(-1).children[0].title, "Run `coor self-update` on that machine.");
  assert.match(rows[0].children.at(-1).children[0].className, /version-amber/);
  assert.match(rows[2].children.at(-1).children[0].className, /version-red/);
  // Issue #199: a current, dev, unknown or newer version shows nothing.
  for (const index of [1, 3, 4, 5]) assert.deepEqual(rows[index].children.at(-1).children, []);
  // Issue #275: the label drops the build metadata of the target.
  const tagged = await browser({
    channels: ["example/repo"],
    snapshot: async () => ({
      ok: true,
      json: async () => ({
        agents: [{ agent_id: "agent-0", role: "worker", client_version: "0.1.1" }],
        leases: [],
        messages: [],
        last_seq: 0,
        broker: { version: "0.1.2+abc1234" },
      }),
    }),
  });
  assert.equal(tagged.el("fleet").children[0].children.at(-1).textContent, "update: v0.1.1 → v0.1.2");
  assert.equal(rows[1].children.at(-1).textContent, "");
  ui.el("outdated").onclick();
  assert.equal(ui.el("fleet").children.length, 2);
  ui.el("clear-filters").onclick();
  assert.equal(ui.el("fleet").children.length, 6);
});

test("build metadata does not change release order and dev targets give no warnings", async () => {
  for (const [target, version, expected] of [
    ["0.1.2", "0.1.2+build-1", false],
    ["0.1.2+build-1", "0.1.1", true],
    ["0.1.2+build-1", "0.1.2-rc.1", true],
    ["0.1.2-dev.1+abcdef0", "0.1.1", false],
    ["0.1.10", "0.1.9", true],
    ["1.0.0", "2.0.0", false],
  ]) {
    const ui = await browser({
      channels: ["example/repo"],
      snapshot: async () => ({
        ok: true,
        json: async () => ({
          agents: [{ agent_id: "agent", role: "worker", client_version: version }],
          leases: [],
          messages: [],
          last_seq: 0,
          broker: { latest_release: target },
        }),
      }),
    });
    assert.equal(ui.el("fleet").textContent.includes("update:"), expected, `${version} vs ${target}`);
  }
});

// Issue #159: the release target is the latest published GitHub release. Mock fetch only: no network.

const release = (tag, extra = {}) => Response.json({ tag_name: tag, draft: false, prerelease: false, ...extra });

function releaseCache(answers) {
  const calls = [];
  const logs = [];
  let clock = 1_000_000;
  const cache = new ReleaseCache({
    fetch: async (url, init) => {
      calls.push({ url, init });
      const answer = answers.shift();
      if (answer instanceof Error) throw answer;
      return answer;
    },
    now: () => clock,
    userAgent: "coor-broker/test",
    log: (line) => logs.push(line),
  });
  return { cache, calls, logs, advance: (ms) => (clock += ms) };
}

test("the release cache reads the latest release once an hour and keeps it when GitHub fails", async () => {
  const { cache, calls, logs, advance } = releaseCache([
    release("v0.1.2"),
    new Response(null, { status: 503 }),
    Object.assign(new Error("timed out"), { name: "TimeoutError" }),
    release("v0.1.3"),
  ]);
  const first = cache.read(DEFAULT_RELEASE_REPO);
  assert.equal(first.value, null);
  assert.ok(first.refresh);
  assert.equal(cache.read(DEFAULT_RELEASE_REPO).refresh, null, "one lookup at a time");
  await first.refresh;
  assert.equal(calls[0].url, "https://api.github.com/repos/NeoTech/agent-swarm/releases/latest");
  assert.equal(calls[0].init.headers["User-Agent"], "coor-broker/test");
  assert.ok(calls[0].init.signal instanceof AbortSignal);
  assert.deepEqual(cache.read(DEFAULT_RELEASE_REPO), { value: "0.1.2", refresh: null });
  advance(RELEASE_TTL_MS - 1);
  assert.equal(cache.read(DEFAULT_RELEASE_REPO).refresh, null, "the value is fresh for one hour");
  advance(1);
  await cache.read(DEFAULT_RELEASE_REPO).refresh;
  assert.equal(cache.read(DEFAULT_RELEASE_REPO).value, "0.1.2", "HTTP 503 keeps the last good value");
  assert.match(logs[0], /HTTP 503/);
  advance(RELEASE_RETRY_MS);
  await cache.read(DEFAULT_RELEASE_REPO).refresh;
  assert.equal(cache.read(DEFAULT_RELEASE_REPO).value, "0.1.2", "a timeout keeps the last good value");
  assert.match(logs[1], /TimeoutError/);
  advance(RELEASE_RETRY_MS);
  await cache.read(DEFAULT_RELEASE_REPO).refresh;
  assert.equal(cache.read(DEFAULT_RELEASE_REPO).value, "0.1.3");
  assert.equal(calls.length, 4);
});

test("the release lookup refuses drafts, prereleases and bad tags, and reads the repository setting", () => {
  assert.deepEqual(releaseVersion({ tag_name: "v0.1.2", draft: false, prerelease: false }), {
    ok: true,
    value: "0.1.2",
  });
  assert.equal(releaseVersion({ tag_name: "v0.1.2", draft: true, prerelease: false }).ok, false);
  assert.equal(releaseVersion({ tag_name: "v0.1.2", draft: false, prerelease: true }).ok, false);
  assert.equal(releaseVersion({ tag_name: "v0.1.3-rc.1", draft: false, prerelease: false }).ok, false);
  assert.equal(releaseVersion({ tag_name: "latest", draft: false, prerelease: false }).ok, false);
  assert.equal(releaseVersion(null).ok, false);
  assert.equal(releaseRepo(undefined), DEFAULT_RELEASE_REPO);
  assert.equal(releaseRepo("example/fork"), "example/fork");
  assert.equal(releaseRepo("../../x"), DEFAULT_RELEASE_REPO);
  assert.equal(releaseRepo("off"), null);
});

test("a console snapshot reports the latest release and does not wait for the lookup", async (t) => {
  const password = randomBytes(32).toString("base64url");
  const lookups = [];
  const mf = await startBroker({
    // A dev version: a release broker makes no lookup, and the build of a tagged commit is a release (#652).
    version: "0.1.1-dev.1+0000000",
    bindings: { COOR_WEB_CONSOLE_VIEW: "viewer:" + createHash("sha256").update(password).digest("hex") },
    releases: (request) => {
      lookups.push({ path: new URL(request.url).pathname, agent: request.headers.get("User-Agent") });
      return release("v0.1.2");
    },
  });
  t.after(() => mf.dispose());
  const broker = async () => {
    const response = await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console`, {
      headers: { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` },
    });
    assert.equal(response.status, 200);
    return (await response.json()).broker;
  };
  const first = await broker();
  assert.ok(first.latest_release === first.version || first.latest_release === "0.1.2");
  // Issue #219: an awaited condition with a deadline, not a counted loop of sleeps.
  await waitFor(async () => (await broker()).latest_release === "0.1.2", "the latest release is 0.1.2");
  assert.equal(lookups.length, 1);
  assert.equal(lookups[0].path, "/repos/NeoTech/agent-swarm/releases/latest");
  assert.match(lookups[0].agent, /^coor-broker\//);
});

// Issue #275: a release broker is the target and asks no one; a dev broker keeps the lookup of #159.
test("the release target is the broker version unless the broker is a dev build", () => {
  let lookups = 0;
  const lookup = (value) => () => {
    lookups++;
    return value;
  };
  assert.equal(releaseTarget(undefined, "0.3.0", lookup("0.4.0")), "0.3.0");
  assert.equal(releaseTarget("", "0.3.0+abc1234", lookup("0.4.0")), "0.3.0+abc1234");
  assert.equal(lookups, 0);
  assert.equal(releaseTarget("0.2.9", "0.3.0", lookup("0.4.0")), "0.2.9");
  assert.equal(releaseTarget("not a version", "0.3.0", lookup("0.4.0")), "0.3.0");
  assert.equal(lookups, 0);
  assert.equal(releaseTarget(undefined, "0.3.1-dev.4+abc1234", lookup("0.3.0")), "0.3.0");
  assert.equal(releaseTarget(undefined, "0.3.1-dev.4+abc1234", lookup(null)), "0.3.1-dev.4+abc1234");
  assert.equal(releaseTarget(undefined, "0.3.1-rc.1", lookup("0.3.0")), "0.3.0");
  assert.equal(lookups, 3);
});

test("COOR_LATEST_RELEASE overrides the lookup", async (t) => {
  const password = randomBytes(32).toString("base64url");
  let lookups = 0;
  const mf = await startBroker({
    bindings: {
      COOR_WEB_CONSOLE_VIEW: "viewer:" + createHash("sha256").update(password).digest("hex"),
      COOR_LATEST_RELEASE: "0.2.0",
    },
    releases: () => {
      lookups++;
      return release("v0.1.2");
    },
  });
  t.after(() => mf.dispose());
  const response = await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console`, {
    headers: { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` },
  });
  assert.equal((await response.json()).broker.latest_release, "0.2.0");
  assert.equal(lookups, 0);
});

test("a dev broker marks a 0.1.1 client for update when the latest release is 0.1.2", async () => {
  const ui = await browser({
    channels: ["example/repo"],
    snapshot: async () => ({
      ok: true,
      json: async () => ({
        agents: [{ agent_id: "agent", role: "worker", client_version: "0.1.1" }],
        leases: [],
        messages: [],
        last_seq: 0,
        broker: { version: "0.1.2-dev.7+e64933c", latest_release: "0.1.2" },
      }),
    }),
  });
  assert.match(ui.el("fleet").textContent, /update: v0\.1\.1 → v0\.1\.2/);
});

test("a synchronous fetch throw does not stop later refreshes", async () => {
  const { cache, logs, advance } = releaseCache([]);
  let throwing = true;
  const answers = [release("v0.1.2")];
  cache.deps.fetch = (url, init) => {
    if (throwing) throw new TypeError("sync");
    return Promise.resolve(answers.shift());
  };
  const first = cache.read(DEFAULT_RELEASE_REPO);
  await first.refresh;
  assert.match(logs[0], /TypeError/);
  throwing = false;
  advance(RELEASE_RETRY_MS);
  const second = cache.read(DEFAULT_RELEASE_REPO);
  assert.ok(second.refresh, "running was cleared");
  await second.refresh;
  assert.equal(cache.read(DEFAULT_RELEASE_REPO).value, "0.1.2");
});

test("a bad COOR_RELEASE_REPO is logged once and . and .. are refused", () => {
  const lines = [];
  const log = (line) => lines.push(line);
  assert.equal(releaseRepo("owner/..", log), DEFAULT_RELEASE_REPO);
  assert.equal(releaseRepo("owner/.", log), DEFAULT_RELEASE_REPO);
  assert.equal(releaseRepo("owner/..", log), DEFAULT_RELEASE_REPO);
  assert.equal(releaseRepo("owner/..", log), DEFAULT_RELEASE_REPO);
  assert.equal(lines.length, 3, "a repeated value logs once in a row");
  assert.match(lines[0], /COOR_RELEASE_REPO/);
  assert.equal(releaseRepo("owner/repo.js", log), "owner/repo.js");
  assert.equal(lines.length, 3, "a good value logs nothing");
});

test("the answer size limit counts bytes and checks Content-Length first", async () => {
  assert.equal(await readLimited(new Response("abc"), 3), "abc");
  assert.equal(await readLimited(new Response("abcd"), 3), null);
  // Three characters of three bytes each: 9 bytes, 3 characters.
  assert.equal(await readLimited(new Response("\u20ac\u20ac\u20ac"), 8), null);
  assert.equal(await readLimited(new Response("\u20ac\u20ac\u20ac"), 9), "\u20ac\u20ac\u20ac");
  let read = false;
  const body = new ReadableStream({
    pull(c) {
      read = true;
      c.close();
    },
  });
  assert.equal(await readLimited(new Response(body, { headers: { "Content-Length": "999" } }), 10), null);
  assert.equal(read, false, "no body read when Content-Length is over the limit");
});
