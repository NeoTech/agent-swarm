// Probe failure diagnostics for issue #68 using the Node test runner and mocked Durable Object responses.

import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { test } from "node:test";
import { health } from "../dist/health.js";
import { startBroker } from "./support/broker.mjs";

test("public health probes _probe with production authentication settings", async (t) => {
  const mf = await startBroker({ devAuth: false });
  t.after(() => mf.dispose());
  const response = await mf.dispatchFetch("https://broker.test/health");
  assert.equal(response.status, 200);
  const data = await response.json();
  assert.equal(data.last_seq, 0);
  assert.equal(data.ok, true);
  assert.equal(typeof data.version, "string");
});

const request = new Request("https://broker.test/health");
const url = new URL(request.url);

test("probe logs the object status and error text but keeps the public response generic", async (t) => {
  const log = t.mock.method(console, "error", () => {});
  const response = await health(request, url, {}, () => ({
    fetch: async () =>
      Response.json({ error: { code: "internal", message: "storage schema unavailable" } }, { status: 500 }),
  }));
  assert.equal(response.status, 503);
  assert.equal((await response.json()).error.message, "the broker could not read the channel");
  const diagnostic = log.mock.calls.flatMap((call) => call.arguments).join(" ");
  assert.match(diagnostic, /500/);
  assert.match(diagnostic, /storage schema unavailable/);
});

test("probe bounds error bodies and preserves the status when a body read fails", async (t) => {
  const log = t.mock.method(console, "error", () => {});
  for (const body of [
    "x".repeat(8193),
    new ReadableStream({
      start(controller) {
        controller.error(new Error("read failed"));
      },
    }),
  ]) {
    const response = await health(request, url, {}, () => ({
      fetch: async () => new Response(body, { status: 502 }),
    }));
    assert.equal(response.status, 503);
  }
  assert.match(log.mock.calls[0].arguments.join(" "), /502 error body exceeds limit/);
  assert.match(log.mock.calls[1].arguments.join(" "), /502 error body unavailable/);
});

test("probe logs exception details and removes generated secrets from diagnostics", async (t) => {
  const log = t.mock.method(console, "error", () => {});
  const env = {
    COOR_ADMIN_SECRET: randomBytes(32).toString("hex"),
    COOR_GITHUB_CLIENT_SECRET: randomBytes(20).toString("hex"),
    // Short and outside the long-run pattern: only the configured-secret pass removes it.
    COOR_GITHUB_WEBHOOK_SECRET: `w!${randomBytes(6).toString("hex")}`,
    COOR_GITHUB_PRIVATE_KEY: `-----BEGIN RSA PRIVATE KEY-----\n${randomBytes(96).toString("base64")}\n-----END RSA PRIVATE KEY-----`,
  };
  const token = `coor1.${randomBytes(8).toString("hex")}.${randomBytes(32).toString("base64url")}`;
  // A fragment of a key line with "+" and "/" must not leak either.
  const keyLine = `${randomBytes(30).toString("base64").slice(0, 36)}+/${randomBytes(6).toString("hex")}`;
  const secrets = [...Object.values(env), token, keyLine];
  for (const failure of ["response", "exception"]) {
    const detail = `storage initialization failed: ${secrets.join(" ")}\nsecond line`;
    const response = await health(request, url, env, () => ({
      fetch: async () => {
        if (failure === "exception") throw new Error(detail);
        return new Response(detail, { status: 500 });
      },
    }));
    assert.equal(response.status, 503);
  }
  for (const call of log.mock.calls) {
    const diagnostic = call.arguments.join(" ");
    assert.match(diagnostic, /storage initialization failed/);
    for (const secret of secrets) assert.equal(diagnostic.includes(secret), false, "diagnostic contains a secret");
    assert.equal(diagnostic.includes("\n"), false);
    assert.ok(diagnostic.length < 1100);
  }
});
