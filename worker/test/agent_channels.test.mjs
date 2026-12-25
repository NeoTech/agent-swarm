// Tests of the channels that an agent uses and of the GitHub titles of the web console on the Workers runtime (NeoTech/agent-swarm#657); Miniflare with a mock GitHub REST API ("Get an issue"), local SQLite. No network and no real token.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { Response as MockResponse } from "miniflare";
import { UNUSED_KEEP_MS, serveDirectory } from "../dist/channel_directory.js";
import { startBroker } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";
import { newAdminSecret } from "./support/tokens.mjs";

const origin = "https://localhost";
const MOVED = "https://api.github.com/repositories/1/issues/8";

async function setup(t) {
  const admin = newAdminSecret();
  const password = randomBytes(32).toString("base64url");
  const hash = createHash("sha256").update(password).digest("hex");
  const asked = [];
  const mf = await startBroker({
    devAuth: false,
    bindings: { COOR_ADMIN_SECRET: admin, COOR_WEB_CONSOLE_VIEW: `observer:${hash}` },
    outboundService: (request) => {
      const { pathname } = new URL(request.url);
      asked.push(pathname);
      if (pathname.endsWith("/issues/8")) return new MockResponse(null, { status: 301, headers: { Location: MOVED } });
      return MockResponse.json({ title: "A title", state: "open", labels: [{ name: "bug", color: "ff0000" }] });
    },
  });
  t.after(() => mf.dispose());
  const login = Buffer.from(`observer:${password}`).toString("base64");
  const web = { Authorization: `Basic ${login}` };
  const read = async (path, headers = web) => {
    const answer = await mf.dispatchFetch(`${origin}${path}`, { headers });
    return { status: answer.status, body: await answer.json() };
  };
  return { read, asked, token: { Authorization: `Bearer ${admin}` } };
}

test("the titles of a channel that an agent uses come from GitHub on the Workers runtime", async (t) => {
  const { read, asked, token } = await setup(t);
  assert.equal((await read("/v1/channels/Example/Used/tokens", token)).status, 200);
  const answer = await read("/console/github/Example/Used/issues/7");
  assert.equal(answer.status, 200, JSON.stringify(answer.body));
  assert.deepEqual([answer.body.title, answer.body.labels], ["A title", [{ name: "bug", color: "ff0000" }]]);
  assert.deepEqual(asked, ["/repos/example/used/issues/7"]);
  // A different address is no answer: the broker does not follow it.
  assert.equal((await read("/console/github/Example/Used/issues/8")).status, 502);
  assert.deepEqual(asked, ["/repos/example/used/issues/7", "/repos/example/used/issues/8"]);
});

test("a web login that opens a channel does not add it to the list or to the titles", async (t) => {
  const { read, asked, token } = await setup(t);
  assert.equal((await read("/v1/channels/Example/Viewed/console")).status, 200);
  assert.deepEqual((await read("/console/channels")).body, { channels: [] });
  assert.equal((await read("/console/github/Example/Viewed/issues/7")).status, 404);
  assert.deepEqual(asked, []);
  assert.equal((await read("/v1/channels/Example/Viewed/tokens", token)).status, 200);
  assert.deepEqual((await read("/console/channels")).body, { channels: ["example/viewed"] });
  assert.equal((await read("/console/github/Example/Viewed/issues/7")).status, 200);
});

test("the list of an older broker: a used channel stays, and an unused name leaves the list", async () => {
  const { sql } = storage();
  sql.exec("CREATE TABLE known_channels (name TEXT PRIMARY KEY)");
  const add = (name) => sql.exec("INSERT OR IGNORE INTO known_channels (name) VALUES (?)", name);
  add("example/used");
  add("example/unused");
  const T0 = Date.UTC(2026, 11, 25);
  const call = (now, body) =>
    serveDirectory(new Request("https://object/directory", body ? { method: "POST", body } : {}), sql, now);
  const list = async (now) => (await call(now)).json();
  const both = ["example/unused", "example/used"];
  assert.deepEqual(await list(T0), { channels: both, agent_channels: [] });
  assert.equal((await call(T0 + 1, "Example/Used")).status, 204);
  assert.deepEqual(await list(T0 + UNUSED_KEEP_MS - 1), { channels: both, agent_channels: ["example/used"] });
  assert.deepEqual(await list(T0 + UNUSED_KEEP_MS), { channels: ["example/used"], agent_channels: ["example/used"] });
  // A Worker of an older version writes only the name during a deployment.
  add("example/late");
  assert.deepEqual((await list(T0 + UNUSED_KEEP_MS)).agent_channels, ["example/used"]);
});
