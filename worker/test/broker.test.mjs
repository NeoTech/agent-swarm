// Local tests of the coor broker skeleton in workerd through Miniflare; no Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { Miniflare } from "miniflare";
import { ENVELOPE_FIELDS, MESSAGE_KINDS } from "../dist/protocol.js";

let mf;

before(async () => {
  mf = new Miniflare({
    modules: true,
    modulesRules: [{ type: "ESModule", include: ["**/*.js"] }],
    scriptPath: new URL("../dist/index.js", import.meta.url).pathname,
    compatibilityDate: "2026-07-01",
    durableObjects: { CHANNEL: { className: "Channel", useSQLite: true } },
  });
  await mf.ready;
});

after(async () => {
  await mf?.dispose();
});

test("health answers with the protocol version", async () => {
  const res = await mf.dispatchFetch("http://localhost/health");
  assert.equal(res.status, 200);
  assert.deepEqual(await res.json(), { ok: true, service: "coor", protocol: 1 });
});

test("a bad channel name is refused at the edge", async () => {
  for (const path of ["/v1/channels/-x/repo/messages", "/v1/channels/owner/../messages", "/v1/channels/owner"]) {
    const res = await mf.dispatchFetch(`http://localhost${path}`);
    assert.equal(res.status, 400, path);
    const body = await res.json();
    assert.equal(body.error.code, "bad_channel");
  }
});

test("a valid channel reaches its Durable Object", async () => {
  const res = await mf.dispatchFetch("http://localhost/v1/channels/NeoTech/Camcraft/messages");
  assert.equal(res.status, 501);
  const body = await res.json();
  assert.equal(body.error.code, "not_implemented");
});

test("an unknown route is 404", async () => {
  const res = await mf.dispatchFetch("http://localhost/nothing");
  assert.equal(res.status, 404);
});

test("the JSON Schema and the Worker agree on the envelope", async () => {
  const schemaUrl = new URL("../../schema/message.schema.json", import.meta.url);
  const schema = JSON.parse(await readFile(schemaUrl, "utf8"));
  assert.deepEqual(schema.required, [...ENVELOPE_FIELDS]);
  assert.deepEqual(schema.properties.kind.enum, [...MESSAGE_KINDS]);
  assert.equal(schema.properties.v.const, 1);
});
