// Worker entry wiring of the lease metadata route (issue #394): the Worker default export, a local channel directory stub and a stubbed global fetch; no network, no real token.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { test } from "node:test";
import worker from "../dist/index.js";

const password = "q".repeat(32);
const token = "ghp_" + "r".repeat(36);
const env = {
  COOR_WEB_CONSOLE_AUTH: "operator:" + createHash("sha256").update(password).digest("hex"),
  COOR_GITHUB_TOKEN: token,
  CHANNEL: {
    idFromName: (name) => name,
    get: () => ({ fetch: async () => Response.json({ agent_channels: ["route-owner/route-repo"] }) }),
  },
};
const auth = { Authorization: "Basic " + Buffer.from("operator:" + password).toString("base64") };
const path = (repo, n = 7) => `https://broker.test/console/github/Route-Owner/${repo}/issues/${n}`;

test("the Worker entry routes /console/github/ to the lease metadata route", async (t) => {
  const calls = [];
  const real = globalThis.fetch;
  globalThis.fetch = async (url) => {
    calls.push(String(url));
    return new Response(JSON.stringify({ title: "Routed", state: "open", labels: [], body: "secret body" }), {
      status: 200,
    });
  };
  t.after(() => {
    globalThis.fetch = real;
  });
  const bare = await worker.fetch(new Request(path("route-repo")), env);
  assert.equal(bare.status, 401, "no login: refused");
  assert.equal(calls.length, 0);
  const answer = await worker.fetch(new Request(path("route-repo"), { headers: auth }), env);
  assert.equal(answer.status, 200);
  assert.deepEqual(await answer.json(), { title: "Routed", state: "open", pr: false, refs: [], labels: [] });
  assert.deepEqual(calls, ["https://api.github.com/repos/route-owner/route-repo/issues/7"]);
});

test("a repository that is not a channel of this broker is refused before any GitHub call", async (t) => {
  const calls = [];
  const real = globalThis.fetch;
  globalThis.fetch = async (url) => {
    calls.push(String(url));
    return new Response("{}", { status: 200 });
  };
  t.after(() => {
    globalThis.fetch = real;
  });
  const answer = await worker.fetch(new Request(path("private-repo"), { headers: auth }), env);
  assert.equal(answer.status, 404);
  assert.equal(calls.length, 0, "no lookup for an unknown repository");
});
