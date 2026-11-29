// Local tests of the coor broker skeleton in workerd through Miniflare; no Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { Miniflare } from "miniflare";
import { ENVELOPE_FIELDS, MESSAGE_KINDS, MAX_BODY_BYTES } from "../dist/protocol.js";
import { parseChannelName } from "../dist/channel.js";

const schemaUrl = new URL("../../schema/message.schema.json", import.meta.url);
const vectorsUrl = new URL("../../schema/channel-names.txt", import.meta.url);

/** Read schema/channel-names.txt: "ok <name> <key>" or "bad <name>" lines. */
async function channelVectors() {
  const text = await readFile(vectorsUrl, "utf8");
  const vectors = [];
  for (const line of text.split("\n")) {
    if (line === "" || line.startsWith("#")) continue;
    const [verdict, name, key] = line.split(" ");
    assert.ok(verdict === "ok" || verdict === "bad", line);
    vectors.push({ ok: verdict === "ok", name, key });
  }
  return vectors;
}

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
  // "owner/.." is not here: the URL parser removes ".." before the Worker
  // reads the path. The shared vectors below pin that rule.
  for (const path of ["/v1/channels/-x/repo/messages", "/v1/channels/o_x/repo/messages", "/v1/channels/owner"]) {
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
  const schema = JSON.parse(await readFile(schemaUrl, "utf8"));
  assert.deepEqual(schema.required, [...ENVELOPE_FIELDS]);
  assert.deepEqual(schema.properties.kind.enum, [...MESSAGE_KINDS]);
  assert.equal(schema.properties.v.const, 1);
});

test("the JSON Schema keeps the rules of docs/protocol.md", async () => {
  const schema = JSON.parse(await readFile(schemaUrl, "utf8"));
  // A reader ignores an unknown field, so no object of the schema is closed.
  assert.notEqual(schema.additionalProperties, false);
  assert.notEqual(schema.$defs.lease.additionalProperties, false);
  // The body limit is in bytes. maxLength counts characters: it is the same
  // number, as an upper bound, and the schema says so.
  assert.equal(schema.properties.body.maxLength, MAX_BODY_BYTES);
  assert.match(schema.properties.body.description, /bytes of UTF-8/);
  // Each kind requires its own field: nonce for msg, lease and event.
  const required = Object.fromEntries(schema.allOf.map((rule) => [rule.if.properties.kind.const, rule.then.required]));
  assert.deepEqual(required, { msg: ["nonce"], lease: ["lease"], event: ["event"] });
  assert.ok(!schema.required.includes("nonce"), "a broker message has no nonce");
});

test("the Worker and the JSON Schema agree with the shared channel-name vectors", async () => {
  const schema = JSON.parse(await readFile(schemaUrl, "utf8"));
  const pattern = new RegExp(schema.properties.channel.pattern, "u");
  const vectors = await channelVectors();
  assert.ok(vectors.length >= 20, "the vector file is not empty");
  for (const v of vectors) {
    const result = parseChannelName(v.name);
    assert.equal(result.ok, v.ok, `Worker: ${v.name}`);
    assert.equal(pattern.test(v.name), v.ok, `schema: ${v.name}`);
    if (result.ok) {
      assert.equal(result.display, v.name);
      assert.equal(result.key, v.key, `key: ${v.name}`);
    }
  }
});

test("names that differ only in case have one Durable Object key", () => {
  const upper = parseChannelName("NeoTech/Camcraft");
  const lower = parseChannelName("neotech/camcraft");
  assert.ok(upper.ok && lower.ok);
  assert.equal(upper.key, lower.key);
});
